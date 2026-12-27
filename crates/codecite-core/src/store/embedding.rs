//! The embedding index's rows: one int8 vector per chunk text and model.
//!
//! A row is keyed by the SHA-256 of the text that was embedded ([`embed_text`]),
//! not by a chunk ID, so a rewritten document's unchanged chunks keep their
//! vectors and only the new text is embedded. The table is opt-in: nothing
//! writes or reads it unless embeddings are on.

use std::collections::HashSet;

use rusqlite::{OptionalExtension as _, params};
use sha2::{Digest as _, Sha256};

use super::Store;
use crate::Result;

/// The most characters (Unicode scalar values, not bytes) of a chunk's
/// head and text that go into an embedding input.
pub const MAX_EMBED_CHARS: usize = 2000;

/// The text a chunk is embedded as: its path, then a space and its heading
/// (`chunk.title`) or, for a chunk with none, its symbol's display name,
/// then a newline and the chunk's text, cut to [`MAX_EMBED_CHARS`] characters
/// at a character boundary:
///
/// ```text
/// <path>[ <heading or symbol>]\n<chunk text>
/// ```
///
/// The SHA-256 of these UTF-8 bytes keys the stored vector across runs, so
/// changing this format means every stored vector is re-embedded.
pub fn embed_text(path: &str, name: Option<&str>, text: &str) -> String {
    let mut full = String::from(path);
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        full.push(' ');
        full.push_str(name);
    }
    full.push('\n');
    full.push_str(text);
    if let Some((end, _)) = full.char_indices().nth(MAX_EMBED_CHARS) {
        full.truncate(end);
    }
    full
}

/// The SHA-256 of an embedding input.
pub fn text_hash(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

fn hash_of(blob: Vec<u8>) -> Result<[u8; 32]> {
    blob.try_into().map_err(|b: Vec<u8>| {
        rusqlite::Error::InvalidColumnType(
            0,
            format!("a {}-byte hash", b.len()),
            rusqlite::types::Type::Blob,
        )
        .into()
    })
}

impl Store {
    /// Whether any vector is stored for `model`.
    pub fn has_embeddings(&self, model: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM embedding WHERE model = ?1)",
            [model],
            |row| row.get(0),
        )?)
    }

    /// The model the corpus was last embedded with, as `meta`'s
    /// `embeddings_model` records it: set by an index run that embeds,
    /// removed by one whose manifest turns embeddings off. Search fuses
    /// dense results only when this is its own model.
    pub fn embeddings_model(&self) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'embeddings_model'",
                [],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Records `model` as the one the corpus is embedded with, or with
    /// `None` removes the record. The vectors are left as they are.
    pub fn set_embeddings_model(&self, model: Option<&str>) -> Result<()> {
        match model {
            Some(model) => self.conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('embeddings_model', ?1)",
                [model],
            )?,
            None => self
                .conn
                .execute("DELETE FROM meta WHERE key = 'embeddings_model'", [])?,
        };
        Ok(())
    }

    /// Stores each chunk's embed hash, `(chunk ID, hash of its
    /// [`embed_text`])` as [`Store::chunks_to_embed`] returns them, in
    /// `chunk.embed_sha256`, where search joins it to the vectors. An index
    /// run that embeds sets it for every current chunk; a chunk written
    /// since has none, and no dense rank, until the next such run. Rows
    /// that already hold the hash are not written.
    pub fn set_embed_hashes(&self, hashes: &[(i64, [u8; 32])]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut set = tx.prepare(
                "UPDATE chunk SET embed_sha256 = ?2
                 WHERE id = ?1 AND embed_sha256 IS NOT ?2",
            )?;
            for (id, hash) in hashes {
                set.execute(params![id, hash.as_slice()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether any current chunk's text has no vector for `model`, or the
    /// chunk has no stored embed hash ([`Store::set_embed_hashes`]), so an
    /// index run with embeddings on has work to do.
    pub fn embeddings_missing(&self, model: &str) -> Result<bool> {
        // A chunk that doesn't name its vector can't be ranked by it.
        let unnamed: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM chunk c
               JOIN document d ON d.id = c.document_id
               JOIN source s ON s.id = d.source_id
               WHERE s.is_current AND c.embed_sha256 IS NULL)",
            [],
            |row| row.get(0),
        )?;
        if unnamed {
            return Ok(true);
        }
        let have = self.embedding_hashes(model)?;
        Ok(self
            .chunks_to_embed()?
            .iter()
            .any(|(_, hash, _)| !have.contains(hash)))
    }

    /// The hashes `model` has a vector for.
    pub fn embedding_hashes(&self, model: &str) -> Result<HashSet<[u8; 32]>> {
        let mut stmt = self
            .conn
            .prepare("SELECT chunk_sha256 FROM embedding WHERE model = ?1")?;
        let mut rows = stmt.query([model])?;
        let mut hashes = HashSet::new();
        while let Some(row) = rows.next()? {
            hashes.insert(hash_of(row.get(0)?)?);
        }
        Ok(hashes)
    }

    /// Stores `model`'s vectors, replacing any it already has for the same
    /// hashes. A vector is stored as raw bytes, one per dimension (each
    /// `i8` reinterpreted as a `u8`), all in one transaction.
    pub fn put_embeddings(&self, model: &str, rows: &[([u8; 32], Vec<i8>)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut put = tx.prepare(
                "INSERT OR REPLACE INTO embedding (chunk_sha256, model, vector)
                 VALUES (?1, ?2, ?3)",
            )?;
            for (hash, vector) in rows {
                let bytes: Vec<u8> = vector.iter().map(|&b| b as u8).collect();
                put.execute(params![hash.as_slice(), model, bytes])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Every chunk of a current source version, as its ID, the hash of its
    /// embedding input and that input ([`embed_text`]).
    pub fn chunks_to_embed(&self) -> Result<Vec<(i64, [u8; 32], String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, d.path, coalesce(c.title, sym.display_name),
               coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
             FROM chunk c
             JOIN document d ON d.id = c.document_id
             JOIN source s ON s.id = d.source_id
             LEFT JOIN document_text t ON t.document_id = d.id
             LEFT JOIN symbol sym ON sym.id = c.symbol_id
             WHERE s.is_current
             ORDER BY c.id",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let path: String = row.get(1)?;
            let name: Option<String> = row.get(2)?;
            let text: Option<String> = row.get(3)?;
            let input = embed_text(&path, name.as_deref(), text.as_deref().unwrap_or(""));
            out.push((row.get(0)?, text_hash(&input), input));
        }
        Ok(out)
    }

    /// Deletes every vector, of any model, whose hash no current chunk has,
    /// and returns how many it deleted. An index run does this at its end.
    /// With no vectors stored it reads nothing else, so a corpus that never
    /// opted in pays nothing for it.
    pub fn prune_embeddings(&self) -> Result<usize> {
        let any: bool =
            self.conn
                .query_row("SELECT EXISTS (SELECT 1 FROM embedding)", [], |row| {
                    row.get(0)
                })?;
        if !any {
            return Ok(0);
        }
        let live: HashSet<[u8; 32]> = self
            .chunks_to_embed()?
            .into_iter()
            .map(|(_, hash, _)| hash)
            .collect();
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT chunk_sha256 FROM embedding")?;
        let mut rows = stmt.query([])?;
        let mut stale = Vec::new();
        while let Some(row) = rows.next()? {
            let hash = hash_of(row.get(0)?)?;
            if !live.contains(&hash) {
                stale.push(hash);
            }
        }
        drop(rows);
        drop(stmt);
        let tx = self.conn.unchecked_transaction()?;
        let mut deleted = 0;
        for hash in &stale {
            deleted += tx.execute(
                "DELETE FROM embedding WHERE chunk_sha256 = ?1",
                [hash.as_slice()],
            )?;
        }
        tx.commit()?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{ChunkRecord, DocumentRecord, SourceRecord};
    use std::fs;

    fn store(name: &str) -> (Store, i64, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("codecite-embed-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open_read_write(&dir.join("corpus.db")).unwrap();
        let id = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: "/src/app",
                revision: "0123456789abcdef0123456789abcdef01234567",
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        (store, id, dir)
    }

    /// A file of one-line functions, a chunk per function.
    fn write(store: &mut Store, source: i64, text: &str) {
        let chunks = text
            .lines()
            .enumerate()
            .map(|(i, line)| ChunkRecord {
                kind: "function",
                start_line: i as u32 + 1,
                end_line: i as u32 + 1,
                text: line,
                number: None,
                anchor: None,
                title: None,
                parent: None,
                strength: &[],
                symbol: None,
                test: false,
            })
            .collect();
        store
            .write_document(
                source,
                &DocumentRecord {
                    path: "src/lib.rs",
                    language: Some("rust"),
                    content_hash: text.as_bytes(),
                    size_bytes: text.len() as u64,
                    dirty: false,
                    text: Some(text),
                    chunks,
                },
            )
            .unwrap();
    }

    /// Each chunk's stored embed hash, by chunk ID.
    fn stored_hashes(store: &Store) -> Vec<(i64, Option<Vec<u8>>)> {
        let mut stmt = store
            .conn
            .prepare("SELECT id, embed_sha256 FROM chunk ORDER BY id")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn set_embed_hashes_stores_each_chunks_hash() {
        let (mut store, source, dir) = store("embed-hashes");
        write(&mut store, source, "fn a() {}\nfn b() {}");
        assert!(stored_hashes(&store).iter().all(|(_, h)| h.is_none()));
        let chunks = store.chunks_to_embed().unwrap();
        let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
        store.set_embed_hashes(&hashes).unwrap();
        let stored = stored_hashes(&store);
        for (id, hash) in &hashes {
            assert!(stored.contains(&(*id, Some(hash.to_vec()))), "{stored:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_chunk_without_its_embed_hash_counts_as_missing() {
        let (mut store, source, dir) = store("hash-missing");
        write(&mut store, source, "fn a() {}");
        let chunks = store.chunks_to_embed().unwrap();
        let rows: Vec<([u8; 32], Vec<i8>)> = chunks.iter().map(|(_, h, _)| (*h, vec![1])).collect();
        store.put_embeddings("m", &rows).unwrap();
        // Every text has a vector, but the chunk doesn't name it yet: a
        // corpus embedded before the column existed.
        assert!(store.embeddings_missing("m").unwrap());
        let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
        store.set_embed_hashes(&hashes).unwrap();
        assert!(!store.embeddings_missing("m").unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn put_then_hashes_round_trips() {
        let (store, _, dir) = store("round-trip");
        assert!(!store.has_embeddings("m").unwrap());
        let rows = vec![([1; 32], vec![-128, 0, 127]), ([2; 32], vec![5, -5, 1])];
        store.put_embeddings("m", &rows).unwrap();
        assert!(store.has_embeddings("m").unwrap());
        assert!(!store.has_embeddings("other").unwrap());
        assert_eq!(
            store.embedding_hashes("m").unwrap(),
            HashSet::from([[1; 32], [2; 32]])
        );
        assert!(store.embedding_hashes("other").unwrap().is_empty());
        let stored: Vec<u8> = store
            .conn
            .query_row(
                "SELECT vector FROM embedding WHERE chunk_sha256 = ?1",
                [[1u8; 32].as_slice()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, [128, 0, 127]);
        // The same hash again replaces the vector.
        store.put_embeddings("m", &[([1; 32], vec![9])]).unwrap();
        assert_eq!(store.embedding_hashes("m").unwrap().len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rewritten_document_with_unchanged_chunks_needs_no_new_embedding() {
        let (mut store, source, dir) = store("rewrite");
        write(&mut store, source, "fn a() {}\nfn b() {}\n");
        let first = store.chunks_to_embed().unwrap();
        assert_eq!(first.len(), 2);
        assert!(first[0].2.starts_with("src/lib.rs\nfn a() {}"), "{first:?}");
        let rows: Vec<_> = first.iter().map(|(_, h, _)| (*h, vec![1i8])).collect();
        store.put_embeddings("m", &rows).unwrap();

        write(&mut store, source, "fn a() {}\nfn b() {}\nfn c() {}\n");
        let have = store.embedding_hashes("m").unwrap();
        let new: Vec<_> = store
            .chunks_to_embed()
            .unwrap()
            .into_iter()
            .filter(|(_, h, _)| !have.contains(h))
            .collect();
        assert_eq!(new.len(), 1, "{new:?}");
        assert!(new[0].2.ends_with("fn c() {}"), "{new:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_removes_vectors_no_chunk_uses() {
        let (mut store, source, dir) = store("prune");
        write(&mut store, source, "fn a() {}\nfn b() {}\n");
        let chunks = store.chunks_to_embed().unwrap();
        let rows: Vec<_> = chunks.iter().map(|(_, h, _)| (*h, vec![1i8])).collect();
        store.put_embeddings("m", &rows).unwrap();
        store.put_embeddings("n", &rows[..1]).unwrap();
        assert_eq!(store.prune_embeddings().unwrap(), 0);

        write(&mut store, source, "fn a() {}\n");
        assert_eq!(store.prune_embeddings().unwrap(), 1);
        assert_eq!(store.embedding_hashes("m").unwrap().len(), 1);
        assert_eq!(store.embedding_hashes("n").unwrap().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_model_record_is_set_read_and_removed() {
        let (store, _, dir) = store("model-record");
        assert_eq!(store.embeddings_model().unwrap(), None);
        store.set_embeddings_model(Some("m@1")).unwrap();
        assert_eq!(store.embeddings_model().unwrap().as_deref(), Some("m@1"));
        store.set_embeddings_model(Some("m@2")).unwrap();
        assert_eq!(store.embeddings_model().unwrap().as_deref(), Some("m@2"));
        store.set_embeddings_model(None).unwrap();
        assert_eq!(store.embeddings_model().unwrap(), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_vectors_are_found_per_model() {
        let (mut store, source, dir) = store("missing");
        // No chunks: nothing is missing.
        assert!(!store.embeddings_missing("m").unwrap());
        write(&mut store, source, "fn a() {}\nfn b() {}\n");
        assert!(store.embeddings_missing("m").unwrap());
        let chunks = store.chunks_to_embed().unwrap();
        let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
        store.set_embed_hashes(&hashes).unwrap();
        store
            .put_embeddings("m", &[(chunks[0].1, vec![1])])
            .unwrap();
        assert!(store.embeddings_missing("m").unwrap());
        store
            .put_embeddings("m", &[(chunks[1].1, vec![1])])
            .unwrap();
        assert!(!store.embeddings_missing("m").unwrap());
        assert!(store.embeddings_missing("other").unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_input_is_cut_at_a_character_boundary() {
        let text = "é".repeat(3000);
        let input = embed_text("a.md", Some("Title"), &text);
        assert_eq!(input.chars().count(), MAX_EMBED_CHARS);
        assert!(input.starts_with("a.md Title\néé"));
        assert_eq!(embed_text("a.rs", None, "x"), "a.rs\nx");
    }
}
