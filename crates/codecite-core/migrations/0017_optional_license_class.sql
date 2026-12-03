-- A source the manifest gives no `use` has no license class: `license_class` becomes nullable. SQLite can't drop a NOT NULL constraint, so `source` is rebuilt.
-- The store turns foreign keys on only after migrating, so the tables that reference `source(id)` keep their rows.

CREATE TABLE new_source (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL,
  kind TEXT NOT NULL,
  url TEXT NOT NULL,
  revision TEXT NOT NULL,
  is_current INTEGER NOT NULL DEFAULT 1,
  obsoleted_by TEXT, updated_by TEXT,
  license_spdx TEXT, license_class TEXT,                           -- adapt | approach_only | quote | excluded, or NULL for none
  indexed_at TEXT NOT NULL,
  guidance INTEGER NOT NULL DEFAULT 0,
  index_run_id INTEGER REFERENCES index_run(id),
  role_globs TEXT
);
INSERT INTO new_source SELECT id, name, kind, url, revision, is_current, obsoleted_by, updated_by, license_spdx, license_class, indexed_at, guidance, index_run_id, role_globs FROM source;
DROP TABLE source;
ALTER TABLE new_source RENAME TO source;
CREATE UNIQUE INDEX source_name ON source(name) WHERE kind <> 'document';
CREATE UNIQUE INDEX source_version ON source(name, revision) WHERE kind = 'document';
