//! Runs one step over a list on several threads and hands its results, in
//! the list's order, to a consumer on the calling thread, so an index run
//! reads and splits files on every core while one thread writes them in
//! path order (#401).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, mpsc};

/// How far the workers may run ahead of the consumer: what [`ordered`]
/// holds in memory at once.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    /// The most items started but not yet consumed.
    pub items: usize,
    /// The most weight, as the caller measures it, started but not yet
    /// consumed. One item heavier than this still runs, alone.
    pub weight: u64,
}

/// What [`ordered`] fails with when it's given no worker state to run
/// `work` with, rather than skipping every item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no worker to split the files on")]
pub(crate) struct NoWorkers;

/// Calls `work` on each of `items`, on one thread per state in `workers`
/// with that state, and `consume` on each item with its result in the
/// items' order, on the calling thread. With one state, it all runs on the
/// calling thread; with none, it fails with [`NoWorkers`] before touching
/// an item.
///
/// A worker starts the item at `i` only when the items from the next one to
/// consume through `i` fit in `window` (by count, and by `weight`), or `i`
/// is the next one to consume, so memory stays bounded however far one slow
/// item holds the consumer up. The first error `consume` returns stops the
/// workers and is returned; a panic in a worker or in `consume` stops the
/// others and is raised again here.
pub(crate) fn ordered<'a, T, S, R, E>(
    items: &'a [T],
    workers: Vec<S>,
    window: Window,
    weight: impl Fn(&T) -> u64 + Sync,
    work: impl Fn(&mut S, &T) -> R + Sync,
    mut consume: impl FnMut(&'a T, R) -> Result<(), E>,
) -> Result<(), E>
where
    T: Sync,
    S: Send,
    R: Send,
    E: From<NoWorkers>,
{
    if workers.len() <= 1 {
        let Some(mut state) = workers.into_iter().next() else {
            return Err(NoWorkers.into());
        };
        for item in items {
            let result = work(&mut state, item);
            consume(item, result)?;
        }
        return Ok(());
    }

    // `before[i]` is the weight of every item before the one at `i`.
    let before: Vec<u64> = std::iter::once(0)
        .chain(items.iter().scan(0u64, |total, item| {
            *total = total.saturating_add(weight(item));
            Some(*total)
        }))
        .collect();
    let fits = |consumed: usize, i: usize| {
        i == consumed
            || (i - consumed < window.items && before[i + 1] - before[consumed] <= window.weight)
    };
    let gate = Gate::default();
    let next = AtomicUsize::new(0);
    let (sender, receiver) = mpsc::channel::<(usize, R)>();

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers.len());
        for mut state in workers {
            let sender = sender.clone();
            let (gate, next, work, fits) = (&gate, &next, &work, &fits);
            handles.push(scope.spawn(move || {
                let _stop = StopOnPanic(gate);
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= items.len() || !gate.wait_until(|consumed| fits(consumed, i)) {
                        break;
                    }
                    let result = work(&mut state, &items[i]);
                    if sender.send((i, result)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(sender);

        let mut consumed = 0;
        let mut waiting: BTreeMap<usize, R> = BTreeMap::new();
        let mut run = || {
            // Ends when every worker has stopped and sent what it had.
            for (i, result) in &receiver {
                waiting.insert(i, result);
                while let Some(result) = waiting.remove(&consumed) {
                    consume(&items[consumed], result)?;
                    consumed += 1;
                    gate.advance(consumed);
                }
            }
            Ok(())
        };
        // Wakes the workers waiting for room once the consumer is done,
        // whether it returned or panicked, so the scope's join never waits
        // on them; dropping the receiver fails the sends of those working.
        let stop = Stop(&gate);
        let outcome = run();
        drop(stop);
        drop(receiver);
        for handle in handles {
            if let Err(panic) = handle.join() {
                std::panic::resume_unwind(panic);
            }
        }
        outcome
    })
}

/// What the consumer tells the workers: how many items it has consumed,
/// and whether to stop.
#[derive(Default)]
struct Gate {
    consumed: Mutex<usize>,
    moved: Condvar,
    stopped: AtomicBool,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, usize> {
        self.consumed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until `ready` holds for the count consumed, and says whether
    /// it did: `false` when the run stopped first.
    fn wait_until(&self, ready: impl Fn(usize) -> bool) -> bool {
        let mut consumed = self.lock();
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return false;
            }
            if ready(*consumed) {
                return true;
            }
            consumed = self
                .moved
                .wait(consumed)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn advance(&self, consumed: usize) {
        *self.lock() = consumed;
        self.moved.notify_all();
    }

    fn stop(&self) {
        // Set under the lock, so a worker between its check and its wait
        // can't miss the wake-up.
        let guard = self.lock();
        self.stopped.store(true, Ordering::Relaxed);
        drop(guard);
        self.moved.notify_all();
    }
}

/// Stops the run when dropped: the consumer's guard, which a panic in
/// `consume` drops too.
struct Stop<'a>(&'a Gate);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Stops the run when its worker panics, so the other workers don't wait
/// for room that the consumer, missing the panicked worker's item, would
/// never make.
struct StopOnPanic<'a>(&'a Gate);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[derive(Debug, PartialEq)]
    enum Stopped {
        At(u64),
        NoWorkers,
    }

    impl From<NoWorkers> for Stopped {
        fn from(_: NoWorkers) -> Self {
            Self::NoWorkers
        }
    }

    const WIDE: Window = Window {
        items: usize::MAX,
        weight: u64::MAX,
    };

    /// Squares each number, the later ones faster, so results arrive out
    /// of order.
    fn squares(threads: usize, window: Window) -> Vec<(u64, u64)> {
        let items: Vec<u64> = (0..200).collect();
        let mut seen = Vec::new();
        ordered(
            &items,
            vec![(); threads],
            window,
            |_| 1,
            |(), n| {
                std::thread::sleep(Duration::from_micros(200 - n));
                n * n
            },
            |n, square| {
                seen.push((*n, square));
                Ok::<_, NoWorkers>(())
            },
        )
        .unwrap();
        seen
    }

    #[test]
    fn results_come_in_the_items_order_on_any_number_of_threads() {
        let expected: Vec<(u64, u64)> = (0..200).map(|n| (n, n * n)).collect();
        for threads in [1, 2, 7, 32] {
            assert_eq!(squares(threads, WIDE), expected, "{threads} threads");
        }
        let narrow = Window {
            items: 3,
            weight: 2,
        };
        assert_eq!(squares(8, narrow), expected);
    }

    #[test]
    fn no_workers_is_an_error_not_an_empty_run() {
        let items: Vec<u64> = (0..10).collect();
        let mut consumed = 0;
        let result = ordered(
            &items,
            Vec::<()>::new(),
            WIDE,
            |_| 1,
            |(), n| *n,
            |_, _| {
                consumed += 1;
                Ok(())
            },
        );
        assert_eq!(result, Err(NoWorkers));
        assert_eq!(consumed, 0);
    }

    #[test]
    fn no_more_than_the_window_is_in_flight() {
        let items: Vec<u64> = (0..300).map(|n| n % 5).collect();
        let window = Window {
            items: 16,
            weight: 20,
        };
        let started = AtomicUsize::new(0);
        let mut consumed = 0usize;
        ordered(
            &items,
            vec![(); 8],
            window,
            |w| *w,
            |(), _| started.fetch_add(1, Ordering::SeqCst),
            |_, _| {
                consumed += 1;
                // Every item started so far is consumed or in the window.
                let started = started.load(Ordering::SeqCst);
                assert!(
                    started - consumed < window.items,
                    "{started} started, {consumed} consumed"
                );
                std::thread::sleep(Duration::from_micros(50));
                Ok::<_, NoWorkers>(())
            },
        )
        .unwrap();
        assert_eq!(consumed, items.len());
    }

    #[test]
    fn an_item_heavier_than_the_window_still_runs() {
        let items = [1u64, 100, 1];
        let mut seen = Vec::new();
        ordered(
            &items,
            vec![(); 4],
            Window {
                items: 8,
                weight: 10,
            },
            |w| *w,
            |(), w| *w,
            |_, w| {
                seen.push(w);
                Ok::<_, NoWorkers>(())
            },
        )
        .unwrap();
        assert_eq!(seen, [1, 100, 1]);
    }

    #[test]
    fn the_first_consumer_error_stops_the_run() {
        let items: Vec<u64> = (0..10_000).collect();
        let worked = AtomicUsize::new(0);
        let mut consumed = Vec::new();
        let result = ordered(
            &items,
            vec![(); 4],
            Window {
                items: 32,
                weight: u64::MAX,
            },
            |_| 1,
            |(), n| {
                worked.fetch_add(1, Ordering::Relaxed);
                *n
            },
            |_, n| {
                if n == 5 {
                    return Err(Stopped::At(n));
                }
                consumed.push(n);
                Ok(())
            },
        );
        assert_eq!(result, Err(Stopped::At(5)));
        assert_eq!(consumed, [0, 1, 2, 3, 4]);
        // The window kept the workers from running far past the error.
        assert!(worked.load(Ordering::Relaxed) < 100);
    }

    #[test]
    #[should_panic(expected = "consumer failed")]
    fn a_consumer_panic_is_raised_and_does_not_hang() {
        let items: Vec<u64> = (0..1_000).collect();
        let _ = ordered(
            &items,
            vec![(); 4],
            Window {
                items: 4,
                weight: u64::MAX,
            },
            |_| 1,
            |(), n| *n,
            |_, n| {
                assert!(n != 10, "consumer failed");
                Ok::<_, NoWorkers>(())
            },
        );
    }

    #[test]
    #[should_panic(expected = "worker failed")]
    fn a_worker_panic_is_raised_and_does_not_hang() {
        let items: Vec<u64> = (0..1_000).collect();
        let _ = ordered(
            &items,
            vec![(); 4],
            Window {
                items: 8,
                weight: u64::MAX,
            },
            |_| 1,
            |(), n| {
                assert!(*n != 10, "worker failed");
                *n
            },
            |_, _| Ok::<_, NoWorkers>(()),
        );
    }
}
