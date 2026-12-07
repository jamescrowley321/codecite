-- Opt-in embedding index: one int8 vector per (embedded text, model), keyed by the SHA-256 of the text so a rewritten document's unchanged chunks keep theirs. Nothing reads the table unless the embedding switch is on.
CREATE TABLE embedding (
  chunk_sha256 BLOB NOT NULL,
  model TEXT NOT NULL,
  vector BLOB NOT NULL,
  PRIMARY KEY (chunk_sha256, model)
) WITHOUT ROWID;
