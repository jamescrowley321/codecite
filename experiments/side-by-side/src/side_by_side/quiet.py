"""Wait for a quiet machine before timing anything (copied from experiments/search-speed)."""

import os
import time
from pathlib import Path

# Processes that mean someone is compiling: the measurement would share the CPU and disk.
BUSY = ('rustc', 'cargo')


def busy_processes(proc=Path('/proc'), names=BUSY):
    """The names of running processes that are in `names`."""
    found = []
    for entry in Path(proc).iterdir():
        if not entry.name.isdigit():
            continue
        try:
            comm = (entry / 'comm').read_text(encoding='utf-8').strip()
        except OSError:
            continue
        if comm in names:
            found.append(comm)
    return sorted(found)


def is_quiet(load1, busy, max_load):
    return not busy and load1 < max_load


def sample():
    return os.getloadavg()[0], busy_processes()


def wait_quiet(max_load, seconds, timeout, poll=10, sample=sample, clock=time.monotonic,
               sleep=time.sleep):
    """Block until the machine has been quiet (no BUSY process, 1-minute load under
    `max_load`) for `seconds` in a row, or `timeout` seconds pass. Returns what to record."""
    start = clock()
    quiet_since = None
    while True:
        load1, busy = sample()
        now = clock()
        if is_quiet(load1, busy, max_load):
            quiet_since = now if quiet_since is None else quiet_since
            if now - quiet_since >= seconds:
                return dict(quiet=True, waited_seconds=round(now - start),
                            load_at_start=list(os.getloadavg()), max_load=max_load,
                            quiet_seconds=seconds)
        else:
            quiet_since = None
        if now - start >= timeout:
            return dict(quiet=False, waited_seconds=round(now - start),
                        load_at_start=list(os.getloadavg()), max_load=max_load,
                        quiet_seconds=seconds, busy=busy)
        sleep(poll)
