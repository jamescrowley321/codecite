//! Whether a corpus is behind its sources.
//!
//! A query reports one thing ([`Store::stale_reason`]): a local checkout's
//! HEAD is no longer the commit it was indexed at. It answers either way.
//! `codecite index --if-stale` looks for every change itself
//! ([`Store::needs_index`]).

use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use super::Store;
use crate::freshness::{Snapshot, head};
use crate::{Result, escape_controls};

/// `codecite index --if-stale` indexes a corpus holding a source that isn't
/// a local checkout once its index is older than this: nothing else tells
/// it that a guidance file changed.
const MAX_AGE_DAYS: f64 = 30.0;

/// The most characters a stale reason runs to.
const MAX_REASON_CHARS: usize = 200;

/// A query's result with why its corpus is stale, if it is: what a
/// query command prints with `--json` and its MCP tool returns. The
/// result's own fields come first, flattened into the same object, and
/// `stale_reason` is left out when the corpus is fresh, so a fresh
/// corpus answers with exactly the result's JSON.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Answer<T> {
    /// The query's result.
    #[serde(flatten)]
    pub result: T,
    /// Why the corpus is stale (`app: HEAD moved from 1a2b3c4d5e6f to
    /// 0f9e8d7c6b5a`), when a local checkout's HEAD moved since the index
    /// run. Index the corpus again to clear it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_reason: Option<String>,
}

/// A local source's snapshot as stored: its HEAD, the three blobs and the
/// git state [`Snapshot::decode`] reads.
type Record = (String, Vec<u8>, Vec<u8>, Vec<u8>, String);

/// The first 12 characters of a commit id, as people quote them.
fn short(sha: &str) -> &str {
    sha.char_indices()
        .nth(12)
        .map_or(sha, |(end, _)| &sha[..end])
}

/// `text` as a stale reason may carry it. The source name in it can be any
/// text, yet every MCP result and `--json` answer carries the reason as
/// codecite's own status, so it is escaped ([`escape_controls`]) and cut to
/// [`MAX_REASON_CHARS`], never inside an escape.
fn bounded(text: &str) -> String {
    let escaped = escape_controls(text);
    if escaped.chars().count() <= MAX_REASON_CHARS {
        return escaped;
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let piece = escape_controls(c.encode_utf8(&mut [0; 4]));
        used += piece.chars().count();
        if used > MAX_REASON_CHARS - 1 {
            break;
        }
        out.push_str(&piece);
    }
    out.push('…');
    out
}

impl Store {
    /// Why the corpus is stale to a query: the first local source, by name,
    /// whose checkout's HEAD isn't the commit it was indexed at. `None`
    /// when there is none. An index's age, staged changes and edits don't
    /// count, and a checkout whose HEAD can't be read is passed over, since
    /// nothing shows it moved.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn stale_reason(&self) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT name, url, revision FROM source WHERE kind = 'local' ORDER BY name",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (name, root, indexed): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            if let Ok(now) = head(Path::new(&root))
                && now != indexed
            {
                return Ok(Some(bounded(&format!(
                    "{name}: HEAD moved from {} to {}",
                    short(&indexed),
                    short(&now)
                ))));
            }
        }
        Ok(None)
    }

    /// `result` with why the corpus is stale, if it is: see
    /// [`Store::stale_reason`].
    ///
    /// # Errors
    ///
    /// As [`Store::stale_reason`].
    pub fn answer<T>(&self, result: T) -> Result<Answer<T>> {
        Ok(Answer {
            result,
            stale_reason: self.stale_reason()?,
        })
    }

    /// Whether `codecite index --if-stale` must index the corpus: a query
    /// calls it stale, a local source's files differ from the snapshot its
    /// index run took ([`Snapshot::check`]) or can't be checked, or it holds
    /// another kind of source and is over 30 days old.
    ///
    /// This reads each source's snapshot and stats every file it lists, so
    /// no query calls it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidCorpus`] when the corpus was never fully
    /// indexed, and SQLite errors.
    pub fn needs_index(&self) -> Result<bool> {
        if self.indexed()?.age_days > MAX_AGE_DAYS && self.holds_a_fetched_source()? {
            return Ok(true);
        }
        if self.stale_reason()?.is_some() {
            return Ok(true);
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.url, f.head, f.files, f.dirs, f.untracked, f.git_state
             FROM source s LEFT JOIN source_freshness f ON f.source_id = s.id
             WHERE s.kind = 'local'",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let root: String = row.get(0)?;
            let Some(head) = row.get(1)? else {
                return Ok(true);
            };
            let (head, files, dirs, untracked, git_state): Record =
                (head, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?);
            // A snapshot that can't be read or checked errs towards stale.
            let unchanged =
                Snapshot::decode(&self.path, head, &files, &dirs, &untracked, git_state)
                    .and_then(|snapshot| snapshot.check(Path::new(&root)))
                    .is_ok_and(|change| change.is_none());
            if !unchanged {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the corpus holds a source that isn't a local checkout.
    fn holds_a_fetched_source(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM source WHERE kind <> 'local')",
            [],
            |row| row.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::freshness::tests::Repo;
    use crate::{SourceRecord, corpora};

    /// A corpus file in its own temporary directory.
    struct Corpus {
        dir: tempfile::TempDir,
        store: Store,
    }

    impl Corpus {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
            store.set_indexed_at().unwrap();
            Corpus { dir, store }
        }

        /// Adds a source of `kind` at `url`, and returns its id.
        fn add(&mut self, name: &str, kind: &str, url: &str, revision: &str) -> i64 {
            self.store
                .upsert_source(&SourceRecord {
                    name,
                    kind,
                    url,
                    revision,
                    is_current: true,
                    obsoleted_by: None,
                    updated_by: None,
                    role_globs: None,
                })
                .unwrap()
        }

        /// Adds `repo` as the local source `name`, as an index run would.
        fn add_local(&mut self, name: &str, repo: &Repo) {
            let root = repo.root().to_str().unwrap();
            let snapshot = Snapshot::take(repo.root()).unwrap();
            let id = self.add(name, "local", root, &snapshot.head);
            self.store.set_freshness(id, Some(&snapshot)).unwrap();
        }

        /// Makes the index `days` days old.
        fn age(&self, days: u32) {
            self.store
                .conn
                .execute(
                    "UPDATE meta SET value = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
                     WHERE key = 'indexed_at'",
                    [format!("-{days} days")],
                )
                .unwrap();
        }

        fn reason(&self) -> Option<String> {
            self.store.stale_reason().unwrap()
        }

        fn needs_index(&self) -> bool {
            self.store.needs_index().unwrap()
        }
    }

    fn move_head(repo: &Repo) {
        repo.git(&["commit", "-q", "--allow-empty", "-m", "next"]);
    }

    #[test]
    fn only_a_moved_head_is_stale_to_a_query() {
        let repo = Repo::new();
        let mut corpus = Corpus::new();
        corpus.add_local("app", &repo);
        corpus.age(90);
        assert_eq!(corpus.reason(), None);
        assert!(!corpus.needs_index());
        let fresh = serde_json::to_value(corpus.store.answer(json!({"n": 1})).unwrap()).unwrap();
        assert_eq!(fresh, json!({"n": 1}));

        repo.write("src/a.rs", "fn a() { staged }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(corpus.reason(), None);
        assert!(corpus.needs_index());

        let from = repo.git(&["rev-parse", "HEAD"]);
        move_head(&repo);
        let to = repo.git(&["rev-parse", "HEAD"]);
        let reason = format!("app: HEAD moved from {} to {}", &from[..12], &to[..12]);
        assert_eq!(corpus.reason(), Some(reason.clone()));
        let stale = serde_json::to_value(corpus.store.answer(json!({"n": 1})).unwrap()).unwrap();
        assert_eq!(stale, json!({"n": 1, "stale_reason": reason}));
    }

    #[test]
    fn the_first_moved_source_by_name_gives_the_reason() {
        let (app, lib) = (Repo::new(), Repo::new());
        let mut corpus = Corpus::new();
        corpus.add_local("lib", &lib);
        corpus.add_local("app", &app);
        move_head(&lib);
        assert!(corpus.reason().unwrap().starts_with("lib: HEAD moved"));
        move_head(&app);
        assert!(corpus.reason().unwrap().starts_with("app: HEAD moved"));
    }

    /// The reason [`Store::answer`] gives for a moved checkout whose source
    /// is called `name` and was indexed at `revision`.
    fn answered(name: &str, revision: &str) -> String {
        let repo = Repo::new();
        let mut corpus = Corpus::new();
        corpus.add(name, "local", repo.root().to_str().unwrap(), revision);
        corpus.store.answer(()).unwrap().stale_reason.unwrap()
    }

    #[test]
    fn the_reason_is_escaped_and_cut_short() {
        let sha = "0123456789abcdef";
        let reason = answered("ev\u{1b}[2J\nil\u{200b}", sha);
        assert!(
            reason.starts_with("ev\\u{1b}[2J\\u{a}il\\u{200b}: HEAD moved from 0123456789ab to "),
            "{reason:?}"
        );

        let long = answered(&"n".repeat(500), sha);
        assert_eq!(long, format!("{}…", "n".repeat(MAX_REASON_CHARS - 1)));
        // An escape that doesn't fit is left out whole.
        let split = answered(&format!("{}\u{200b}", "n".repeat(195)), sha);
        assert_eq!(split, format!("{}…", "n".repeat(195)));
    }

    #[test]
    fn a_revision_that_is_not_hex_is_still_cut_to_12_characters() {
        // Byte 12 is inside the `é`.
        let reason = answered("app", "0123456789aéand a long tail");
        assert!(
            reason.starts_with("app: HEAD moved from 0123456789aé to "),
            "{reason}"
        );
    }

    #[test]
    fn if_stale_indexes_a_checkout_it_cannot_check() {
        let repo = Repo::new();
        let head = repo.git(&["rev-parse", "HEAD"]);
        let root = repo.root().to_str().unwrap().to_owned();
        // No snapshot, as in a corpus from before there was one.
        let mut corpus = Corpus::new();
        corpus.add("app", "local", &root, &head);
        assert_eq!(corpus.reason(), None);
        assert!(corpus.needs_index());
        // One that doesn't decode.
        corpus.add_local("app", &repo);
        assert!(!corpus.needs_index());
        corpus
            .store
            .conn
            .execute("UPDATE source_freshness SET files = x'00ff00'", [])
            .unwrap();
        assert_eq!(corpus.reason(), None);
        assert!(corpus.needs_index());
        // A checkout that is gone.
        corpus.add_local("app", &repo);
        drop(repo);
        assert_eq!(corpus.reason(), None);
        assert!(corpus.needs_index());
    }

    #[test]
    fn if_stale_indexes_a_fetched_source_after_30_days() {
        for kind in ["git", "document", "guidance"] {
            let repo = Repo::new();
            let mut corpus = Corpus::new();
            corpus.add_local("app", &repo);
            corpus.add("dep", kind, "https://example.com/dep", "0123");
            corpus.age(29);
            assert!(!corpus.needs_index(), "{kind}");
            corpus.age(31);
            assert!(corpus.needs_index(), "{kind}");
            assert_eq!(corpus.reason(), None, "{kind}");
        }
    }

    #[test]
    fn corpora_reports_what_a_query_reports() {
        let repo = Repo::new();
        let mut corpus = Corpus::new();
        corpus.add_local("app", &repo);
        corpus.age(90);
        let info = |corpus: &Corpus| corpora(corpus.dir.path(), None).unwrap().corpora[0].clone();
        let fresh = info(&corpus);
        assert_eq!((fresh.stale, fresh.stale_reason), (Some(false), None));
        move_head(&repo);
        let stale = info(&corpus);
        assert_eq!(
            (stale.stale, stale.stale_reason),
            (Some(true), corpus.reason())
        );
    }
}
