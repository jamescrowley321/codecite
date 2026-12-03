-- What an index run saw of each local source, so a query can tell whether the checkout changed since: HEAD's commit, then the blobs `codecite_core::freshness::Snapshot` encodes (every listed file's size and mtime, each directory's mtime, the untracked files, the stat of git's index and info/exclude).
-- Git and document sources have no row. Deleting the source deletes its row.
CREATE TABLE source_freshness (
  source_id INTEGER PRIMARY KEY REFERENCES source(id) ON DELETE CASCADE,
  head TEXT NOT NULL,
  files BLOB NOT NULL,
  dirs BLOB NOT NULL,
  untracked BLOB NOT NULL,
  git_state TEXT NOT NULL
);
