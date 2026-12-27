//! Writing sources and their documents into the store. Each call is one
//! savepoint, so a document is either fully written or not at all: its
//! own transaction outside an index run, and part of the run's one
//! transaction inside it.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::lines::LineStarts;
use super::search::name_key;
use super::{Store, staleness};
use crate::freshness::Taken;
use crate::{
    Keyword, Result, Role, RoleGlobs, RoleRules, TERMS_VERSION, identifier_terms, text_terms,
};

/// A source to create or update. A document is matched by its name and
/// revision, since each pinned version is its own source; any other source
/// by its name alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRecord<'a> {
    /// The name results cite. A document's versions share it.
    pub name: &'a str,
    /// `local`, `git` or `document`.
    pub kind: &'a str,
    /// The repository URL, local path or document URL.
    pub url: &'a str,
    /// The commit SHA, or a document's sha256.
    pub revision: &'a str,
    /// Whether this is the version of a document that queries cite by
    /// default. Always true for a source that isn't a document.
    pub is_current: bool,
    /// The document that replaces this one, as the manifest names it.
    pub obsoleted_by: Option<&'a str>,
    /// A document that amends this one, as the manifest names it.
    pub updated_by: Option<&'a str>,
    /// The source's own role globs, which replace the path conventions for
    /// the roles they name. `None` keeps every convention.
    pub role_globs: Option<&'a RoleGlobs>,
}

/// A stored document, as an index run compares it with the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDocument {
    /// The sha256 of the bytes it was written from.
    pub content_hash: Vec<u8>,
    /// The chunker version that split it: `codecite_index::CHUNKER_VERSION`
    /// in the build that wrote it, or 0 for a document written without one.
    pub chunker_version: u32,
    /// The [`TERMS_VERSION`] that made its full-text rows.
    pub terms_version: u32,
}

impl StoredDocument {
    /// Whether splitting bytes with sha256 `hash` again with the chunker at
    /// `chunker_version` would store the same rows: the bytes are the same,
    /// and that chunker and this build's terms rules wrote it.
    pub fn is_current(&self, hash: &[u8], chunker_version: u32) -> bool {
        self.content_hash == hash
            && self.chunker_version == chunker_version
            && self.terms_version == TERMS_VERSION
    }
}

/// A document and every chunk in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentRecord<'a> {
    /// The path from the source's root, `/`-separated.
    pub path: &'a str,
    /// The language name, when one was detected.
    pub language: Option<&'a str>,
    /// The sha256 of the file's bytes.
    pub content_hash: &'a [u8],
    /// The file's size in bytes.
    pub size_bytes: u64,
    /// Whether the file differs from the source's revision.
    pub dirty: bool,
    /// The file's text, which `read` cites lines of. `None` for a spec,
    /// whose sections and steps are its text.
    pub text: Option<&'a str>,
    /// The chunks, in order.
    pub chunks: Vec<ChunkRecord<'a>>,
}

/// One chunk of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkRecord<'a> {
    /// `function`, `class`, `section`, `step` or `window`.
    pub kind: &'a str,
    /// The first line, counting from 1.
    pub start_line: u32,
    /// The last line, inclusive.
    pub end_line: u32,
    /// The chunk's text.
    pub text: &'a str,
    /// A spec section's number (`3.1.3.7`), or a step's (`13`).
    pub number: Option<&'a str>,
    /// A spec section's own anchor, without the `#`: `IDTokenValidation`.
    pub anchor: Option<&'a str>,
    /// A section's heading.
    pub title: Option<&'a str>,
    /// The index, in [`DocumentRecord::chunks`], of the enclosing section
    /// of a spec section or step. It must be an earlier chunk.
    pub parent: Option<usize>,
    /// The requirement keywords in a spec section or step, stored as
    /// `MUST,SHOULD`. Empty for code.
    pub strength: &'a [Keyword],
    /// The definition the chunk holds.
    pub symbol: Option<SymbolRecord<'a>>,
    /// Whether the chunk is test code inside a file that is not a test
    /// file by its path, such as a Rust `#[test]` function. Search then
    /// gives it [`Role::Test`](crate::Role::Test), whatever its document's
    /// role.
    pub test: bool,
}

/// A definition, stored in `symbol`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolRecord<'a> {
    /// The SCIP symbol string.
    pub id: String,
    /// The name as written.
    pub display_name: &'a str,
    /// What kind of definition it is.
    pub kind: &'a str,
}

impl Store {
    /// Creates the source, or updates the stored one's other fields and
    /// `indexed_at`, and returns its ID. Whether it is guidance is left as
    /// it is: [`Store::set_guidance`] and [`Store::clear_guidance`] change
    /// that, so a guidance source being indexed again never answers with no
    /// rules in between. A document version is the stored
    /// document with the same name and revision; any other source is the
    /// stored one with the same name that isn't a document.
    pub fn upsert_source(&mut self, source: &SourceRecord<'_>) -> Result<i64> {
        // Compile the globs before writing anything, so a bad one changes
        // nothing.
        let rules = source.role_globs.map(RoleRules::new).transpose()?;
        let globs = source
            .role_globs
            .filter(|g| !g.is_default())
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        // An upsert names the unique index it conflicts on, and a partial
        // index is named by its columns plus its `WHERE`.
        let conflict = if source.kind == "document" {
            "(name, revision) WHERE kind = 'document'"
        } else {
            "(name) WHERE kind <> 'document'"
        };
        // A `Savepoint` rolls back when it is dropped without `commit`, so
        // an error on any `?` below leaves no half-updated roles.
        let tx = self.conn.savepoint()?;
        // The globs stored before this upsert: `None` for a new source,
        // which has no documents to re-derive.
        let before: Option<Option<String>> = tx
            .query_row(
                // The row the upsert below conflicts with: the same name,
                // and the same revision for a document.
                "SELECT role_globs FROM source
                 WHERE name = ?1 AND (kind = 'document') = ?3
                   AND (kind <> 'document' OR revision = ?2)",
                params![source.name, source.revision, source.kind == "document"],
                |row| row.get(0),
            )
            .optional()?;
        let id = tx.query_row(
            &format!(
                "INSERT INTO source (name, kind, url, revision, is_current, obsoleted_by,
                   updated_by, role_globs, indexed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                         strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
                 ON CONFLICT {conflict} DO UPDATE SET
                   kind = excluded.kind, url = excluded.url, revision = excluded.revision,
                   is_current = excluded.is_current, obsoleted_by = excluded.obsoleted_by,
                   updated_by = excluded.updated_by, role_globs = excluded.role_globs,
                   indexed_at = excluded.indexed_at
                 RETURNING id"
            ),
            params![
                source.name,
                source.kind,
                source.url,
                source.revision,
                source.is_current,
                source.obsoleted_by,
                source.updated_by,
                globs,
            ],
            |row| row.get(0),
        )?;
        if before.is_some_and(|before| before != globs) {
            rederive_roles(&tx, id, source.kind, &rules.unwrap_or_default())?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Marks the source as no longer guidance and deletes its rule scopes,
    /// in one transaction, so a guidance source the manifest turns into a
    /// plain document stops giving rules.
    pub fn clear_guidance(&mut self, source_id: i64) -> Result<()> {
        let tx = self.conn.savepoint()?;
        tx.execute("UPDATE source SET guidance = 0 WHERE id = ?1", [source_id])?;
        tx.execute("DELETE FROM rule_scope WHERE source_id = ?1", [source_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Each document stored for the source, by path: its content hash and
    /// the versions that derived its rows.
    pub fn stored_documents(&self, source_id: i64) -> Result<HashMap<String, StoredDocument>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, content_hash, chunker_version, terms_version
             FROM document WHERE source_id = ?1",
        )?;
        let rows = stmt.query_map([source_id], |row| {
            Ok((
                row.get(0)?,
                StoredDocument {
                    content_hash: row.get(1)?,
                    chunker_version: row.get(2)?,
                    terms_version: row.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The language stored for the document at `path` in the source:
    /// `None` when there is no such document, `Some(None)` when it has no
    /// language.
    pub fn document_language(&self, source_id: i64, path: &str) -> Result<Option<Option<String>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT language FROM document WHERE source_id = ?1 AND path = ?2",
                params![source_id, path],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Whether the document at `path` in the source stores its text: false
    /// for a spec or guidance, whose chunks are their text, and when there
    /// is no such document.
    pub fn document_has_text(&self, source_id: i64, path: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM document_text WHERE document_id = d.id)
                 FROM document d WHERE d.source_id = ?1 AND d.path = ?2",
                params![source_id, path],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Records that `adapter` found nothing it reads in the bytes whose
    /// content hash is `hash` (hex), as chunker version `chunker_version`
    /// reads them. The answer depends on those two alone, so the next run
    /// can keep the bytes' generic split without reading them again.
    pub fn set_adapter_refused(
        &self,
        adapter: &str,
        hash: &str,
        chunker_version: u32,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
            params![
                adapter_refused_key(adapter, hash),
                chunker_version.to_string()
            ],
        )?;
        Ok(())
    }

    /// Whether [`Store::set_adapter_refused`] recorded `adapter` refusing
    /// the bytes `hash` at `chunker_version`.
    pub fn adapter_refused(&self, adapter: &str, hash: &str, chunker_version: u32) -> Result<bool> {
        let version: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [adapter_refused_key(adapter, hash)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(version == Some(chunker_version.to_string()))
    }

    /// Writes a document no chunker split, such as one made by hand, as
    /// [`Store::write_split_document`] does with chunker version 0: the
    /// next index run splits it again.
    pub fn write_document(
        &mut self,
        source_id: i64,
        document: &DocumentRecord<'_>,
    ) -> Result<usize> {
        self.write_split_document(source_id, document, 0)
    }

    /// Lowers the most bytes SQLite stores in one value or row on this
    /// connection, so tests can reach `SQLITE_TOOBIG` without a 1 GB file.
    #[doc(hidden)]
    pub fn set_length_limit(&self, bytes: i32) -> Result<()> {
        self.conn
            .set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, bytes)?;
        Ok(())
    }

    /// Replaces the document at `document.path` in the source, with its
    /// chunks, symbols and full-text rows, in one savepoint, stamped with
    /// `chunker_version`, the version of the chunker that split it, and
    /// this build's [`TERMS_VERSION`]. Returns how many chunks were
    /// written.
    pub fn write_split_document(
        &mut self,
        source_id: i64,
        document: &DocumentRecord<'_>,
        chunker_version: u32,
    ) -> Result<usize> {
        let terms = ChunkTerms::new(document);
        self.write_split_document_with(source_id, document, &terms, chunker_version)
    }

    /// [`Store::write_split_document`], with the full-text rows worked out
    /// beforehand by [`ChunkTerms::new`], as an index run does on the
    /// threads that split its files.
    ///
    /// # Panics
    ///
    /// When `terms` holds a different number of chunks from `document`: it
    /// was made from another document.
    pub fn write_split_document_with(
        &mut self,
        source_id: i64,
        document: &DocumentRecord<'_>,
        terms: &ChunkTerms,
        chunker_version: u32,
    ) -> Result<usize> {
        let tx = self.conn.savepoint()?;
        let rules = source_rules(&tx, source_id)?;
        let ids = write_rows(&tx, source_id, &rules, document, terms, chunker_version)?;
        insert_terms(&tx, &ids, terms)?;
        tx.commit()?;
        Ok(ids.len())
    }

    /// Writes each of `documents` as [`Store::write_split_document_with`]
    /// does, all in one savepoint, with every full-text row after every
    /// other row. `chunk_fts` moves its pending terms to disk at every
    /// savepoint, a statement's own included, so a savepoint per document,
    /// or another document's upsert after its full-text rows, would write
    /// a segment per document and merge them over and over.
    ///
    /// Returns each document's chunk count, or `None` for one with a row
    /// too big for SQLite, which isn't written. A batch that meets such a
    /// row is rolled back and written again a document at a time, so the
    /// others are stored as they would be alone.
    ///
    /// # Panics
    ///
    /// As [`Store::write_split_document_with`] does.
    pub fn write_split_documents(
        &mut self,
        source_id: i64,
        documents: &[(DocumentRecord<'_>, &ChunkTerms)],
        chunker_version: u32,
    ) -> Result<Vec<Option<usize>>> {
        match self.write_batch(source_id, documents, chunker_version) {
            Err(err) if err.is_too_big() => documents
                .iter()
                .map(|(document, terms)| {
                    match self.write_split_document_with(
                        source_id,
                        document,
                        terms,
                        chunker_version,
                    ) {
                        Ok(chunks) => Ok(Some(chunks)),
                        Err(err) if err.is_too_big() => Ok(None),
                        Err(err) => Err(err),
                    }
                })
                .collect(),
            written => written.map(|counts| counts.into_iter().map(Some).collect()),
        }
    }

    /// [`Store::write_split_documents`] in one savepoint, failing whole on
    /// any error.
    fn write_batch(
        &mut self,
        source_id: i64,
        documents: &[(DocumentRecord<'_>, &ChunkTerms)],
        chunker_version: u32,
    ) -> Result<Vec<usize>> {
        let tx = self.conn.savepoint()?;
        let rules = source_rules(&tx, source_id)?;
        let ids = documents
            .iter()
            .map(|(document, terms)| {
                write_rows(&tx, source_id, &rules, document, terms, chunker_version)
            })
            .collect::<Result<Vec<_>>>()?;
        for (ids, (_, terms)) in ids.iter().zip(documents) {
            insert_terms(&tx, ids, terms)?;
        }
        tx.commit()?;
        Ok(ids.iter().map(Vec::len).collect())
    }

    /// Sets `dirty` on a stored document whose content is unchanged.
    pub fn set_dirty(&mut self, source_id: i64, path: &str, dirty: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE document SET dirty = ?3 WHERE source_id = ?1 AND path = ?2",
            params![source_id, path, dirty],
        )?;
        Ok(())
    }

    /// Deletes the document at `path` in the source. Its chunks, their
    /// full-text rows, its symbols and the edges it is evidence for go with
    /// it, in the same statement.
    pub fn delete_document(&mut self, source_id: i64, path: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM document WHERE source_id = ?1 AND path = ?2",
            params![source_id, path],
        )?;
        Ok(())
    }

    /// Deletes every source whose ID is not in `keep`, with everything
    /// stored for it, in one transaction. Returns the deleted sources as
    /// citations name them, sorted: `app`, or `rfc9449@sha256:1a2b3c4d5e6f`
    /// for a document version.
    pub fn delete_sources_except(&mut self, keep: &[i64]) -> Result<Vec<String>> {
        let tx = self.conn.savepoint()?;
        let mut sources: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, CASE kind WHEN 'document' THEN name || '@sha256:' || substr(revision, 1, 12)
                   ELSE name END AS label
                 FROM source ORDER BY label",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        sources.retain(|(id, _)| !keep.contains(id));
        let mut delete = tx.prepare("DELETE FROM source WHERE id = ?1")?;
        let mut forget = tx.prepare("DELETE FROM meta WHERE key = ?1")?;
        for (id, _) in &sources {
            // `ON DELETE CASCADE` takes the documents, and they take
            // their chunks, symbols and edges. Its quick freshness record
            // is in `meta`, which no cascade reaches.
            delete.execute([id])?;
            forget.execute([staleness::quick_key(*id)])?;
        }
        drop(delete);
        drop(forget);
        tx.commit()?;
        Ok(sources.into_iter().map(|(_, label)| label).collect())
    }

    /// Replaces the source's freshness records with `taken`, or deletes
    /// them when `taken` is `None`, as for a source that isn't a local
    /// checkout (a git source with a local source's old name, say).
    ///
    /// The snapshot goes to `source_freshness`, which only
    /// `codecite index --if-stale` reads. The quick record goes to `meta`,
    /// one small row a query reads without touching the snapshot's blobs.
    pub fn set_freshness(&mut self, source_id: i64, taken: Option<&Taken>) -> Result<()> {
        let key = staleness::quick_key(source_id);
        match taken {
            Some(Taken { quick, snapshot }) => {
                self.conn.execute(
                    "INSERT OR REPLACE INTO source_freshness
                         (source_id, head, files, dirs, untracked, git_state)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        source_id,
                        snapshot.head,
                        snapshot.files_blob(),
                        snapshot.dirs_blob(),
                        snapshot.untracked_blob(),
                        snapshot.git_state,
                    ],
                )?;
                self.conn.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                    [key, quick.encode()],
                )?;
            }
            None => {
                self.conn.execute(
                    "DELETE FROM source_freshness WHERE source_id = ?1",
                    [source_id],
                )?;
                self.conn
                    .execute("DELETE FROM meta WHERE key = ?1", [key])?;
            }
        }
        Ok(())
    }

    /// Records when the corpus was last indexed, in `meta.indexed_at`, and
    /// the manifest's `max_age_days`, so queries can refuse a stale index
    /// without reading the manifest.
    pub fn set_indexed_at(&mut self, max_age_days: u32) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value)
             VALUES ('indexed_at', strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
                    ('max_age_days', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [max_age_days.to_string()],
        )?;
        Ok(())
    }

    /// What an index run records as it ends, in one statement so that a
    /// corpus is never marked fresh with the last run's settings: when it
    /// was indexed and the manifest's `max_age_days`, as
    /// [`Store::set_indexed_at`] does, the manifest's `max_results`
    /// ([`Store::max_results`]) and its `freshness_check`
    /// ([`Store::freshness_check`]).
    pub fn set_indexed_at_and_settings(
        &mut self,
        max_age_days: u32,
        max_results: u32,
        freshness_check: bool,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value)
             VALUES ('indexed_at', strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
                    ('max_age_days', ?1),
                    ('max_results', ?2),
                    ('freshness_check', ?3)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [
                max_age_days.to_string(),
                max_results.to_string(),
                freshness_check.to_string(),
            ],
        )?;
        Ok(())
    }

    /// Replaces the stored document aliases with `aliases`, so `read` can
    /// resolve `OIDC Core §3.1` without the manifest.
    pub fn set_aliases<'a>(
        &mut self,
        aliases: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        let tx = self.conn.savepoint()?;
        tx.execute("DELETE FROM alias", [])?;
        let mut insert = tx.prepare("INSERT INTO alias (alias, name) VALUES (?1, ?2)")?;
        for (alias, name) in aliases {
            insert.execute([alias, name])?;
        }
        drop(insert);
        tx.commit()?;
        Ok(())
    }
}

/// The `meta` key of [`Store::set_adapter_refused`]'s record.
fn adapter_refused_key(adapter: &str, hash: &str) -> String {
    format!("adapter_refused:{adapter}:{hash}")
}

/// Replaces one document, as [`Store::write_split_document_with`]
/// describes, inside the caller's savepoint, all but its full-text rows,
/// which [`insert_terms`] writes from the chunk IDs this returns. `rules`
/// are its source's kind and role rules, from [`source_rules`].
fn write_rows(
    tx: &Connection,
    source_id: i64,
    (source_kind, rules): &(String, RoleRules),
    document: &DocumentRecord<'_>,
    terms: &ChunkTerms,
    chunker_version: u32,
) -> Result<Vec<i64>> {
    assert_eq!(
        terms.chunks.len(),
        document.chunks.len(),
        "the terms of another document"
    );
    // What the document is for, stored so that search reads its weight
    // instead of working it out for every candidate it ranks.
    let role = Role::classify(document.path, source_kind, document.text.is_some(), rules);
    let document_id: i64 = tx
        .prepare_cached(
            "INSERT INTO document (source_id, path, language, content_hash, size_bytes, dirty,
                                   role, role_weight, chunker_version, terms_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (source_id, path) DO UPDATE SET
               language = excluded.language, content_hash = excluded.content_hash,
               size_bytes = excluded.size_bytes, dirty = excluded.dirty,
               role = excluded.role, role_weight = excluded.role_weight,
               chunker_version = excluded.chunker_version,
               terms_version = excluded.terms_version
             RETURNING id",
        )?
        .query_row(
            params![
                source_id,
                document.path,
                document.language,
                document.content_hash,
                // SQLite integers are i64; no file comes near i64::MAX bytes.
                i64::try_from(document.size_bytes).unwrap_or(i64::MAX),
                document.dirty,
                role.as_str(),
                role.weight(),
                chunker_version,
                TERMS_VERSION,
            ],
            |row| row.get(0),
        )?;
    // The text sits in its own table so that search, which reads the
    // role above for every candidate, never walks past it (#308).
    // `None` means the document has no text row at all, not a NULL one.
    match document.text {
        Some(text) => tx
            .prepare_cached(
                "INSERT INTO document_text (document_id, text) VALUES (?1, ?2)
                 ON CONFLICT (document_id) DO UPDATE SET text = excluded.text",
            )?
            .execute(params![document_id, text])?,
        None => tx
            .prepare_cached("DELETE FROM document_text WHERE document_id = ?1")?
            .execute([document_id])?,
    };
    clear_document(tx, document_id)?;
    insert_chunks(tx, document_id, document)
}

/// Inserts the full-text rows `terms` holds for the chunks `ids`, in
/// `chunk_fts`, the one full-text table search ranks every kind of chunk
/// in.
fn insert_terms(tx: &Connection, ids: &[i64], terms: &ChunkTerms) -> Result<()> {
    let mut fts = tx.prepare_cached(
        "INSERT INTO chunk_fts (rowid, symbol, path, terms) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (id, [symbol, text]) in ids.iter().zip(&terms.chunks) {
        fts.execute(params![id, symbol, terms.path, text])?;
    }
    Ok(())
}

/// Deletes a document's chunks, their full-text rows, its symbols, its
/// occurrences and the edges it is evidence for, keeping the document row.
fn clear_document(tx: &Connection, document_id: i64) -> Result<()> {
    // The `chunk_fts_delete` trigger deletes each chunk's full-text row.
    for table_filter in [
        "chunk WHERE document_id = ?1",
        "symbol WHERE document_id = ?1",
        "edge WHERE evidence_doc = ?1",
        "occurrence WHERE document_id = ?1",
    ] {
        tx.prepare_cached(&format!("DELETE FROM {table_filter}"))?
            .execute([document_id])?;
    }
    Ok(())
}

/// The full-text row of one chunk: the terms of its symbol's name, of its
/// document's path and of its text, for `chunk_fts`'s `symbol`, `path` and
/// `terms` columns. The one rule [`ChunkTerms`] writes by, and the
/// migration that refills `chunk_fts` too.
pub(super) fn fts_row(symbol: Option<&str>, path: &str, text: &str) -> [String; 3] {
    let [symbol, text] = chunk_terms(symbol, text);
    [symbol, text_terms(path), text]
}

/// The `symbol` and `terms` columns of [`fts_row`], which don't depend on
/// the path.
fn chunk_terms(symbol: Option<&str>, text: &str) -> [String; 2] {
    [
        symbol.map_or_else(String::new, identifier_terms),
        text_terms(text),
    ]
}

/// A document's full-text rows, one per chunk, as [`fts_row`] makes them,
/// worked out apart from the write so another thread can do it: on a large
/// corpus they cost about as much as the inserts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChunkTerms {
    /// The terms of the document's path, the same in every row.
    path: String,
    /// Each chunk's symbol terms and text terms, in order.
    chunks: Vec<[String; 2]>,
}

impl ChunkTerms {
    /// The full-text rows of `document`'s chunks.
    pub fn new(document: &DocumentRecord<'_>) -> Self {
        let path = text_terms(document.path);
        let chunks = document
            .chunks
            .iter()
            .map(|c| chunk_terms(c.symbol.as_ref().map(|s| s.display_name), c.text))
            .collect();
        ChunkTerms { path, chunks }
    }
}

/// Inserts a document's symbols and chunks, and returns the chunks' IDs in
/// order.
fn insert_chunks(
    tx: &Connection,
    document_id: i64,
    document: &DocumentRecord<'_>,
) -> Result<Vec<i64>> {
    let mut symbol = tx.prepare_cached(
        "INSERT INTO symbol (id, display_name, kind, document_id, start_line, end_line, name_key)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut chunk = tx.prepare_cached(
        "INSERT INTO chunk (document_id, start_line, end_line, kind, symbol_id, number, anchor,
           title, parent_id, strength, text, role, role_weight)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    // A chunk whose text is its lines of the stored document text stores
    // none of its own; readers cut it from the document's.
    let lines = document.text.map(LineStarts::new);
    // Chunk IDs as they are assigned, so a later chunk can name its parent.
    let mut ids: Vec<i64> = Vec::with_capacity(document.chunks.len());
    for c in &document.chunks {
        if let Some(s) = &c.symbol {
            symbol.execute(params![
                s.id,
                s.display_name,
                s.kind,
                document_id,
                c.start_line,
                c.end_line,
                name_key(s.display_name),
            ])?;
        }
        debug_assert!(c.parent.is_none_or(|p| p < ids.len()), "parent after child");
        let parent_id = c.parent.and_then(|p| ids.get(p).copied());
        let strength = (!c.strength.is_empty()).then(|| {
            let words: Vec<&str> = c.strength.iter().map(|k| k.as_str()).collect();
            words.join(",")
        });
        // A chunk's own role is stored only when it has one: NULL is its
        // document's.
        let role = c.test.then_some(Role::Test);
        let chunk_id = chunk.insert(params![
            document_id,
            c.start_line,
            c.end_line,
            c.kind,
            c.symbol.as_ref().map(|s| &s.id),
            c.number,
            c.anchor,
            c.title,
            parent_id,
            strength,
            own_text(lines.as_ref(), c),
            role.map(Role::as_str),
            role.map(Role::weight),
        ])?;
        ids.push(chunk_id);
    }
    Ok(ids)
}

/// The source's kind and its compiled role rules: its stored globs, or the
/// conventions when it has none.
fn source_rules(conn: &Connection, source_id: i64) -> Result<(String, RoleRules)> {
    let (kind, globs): (String, Option<String>) = conn.query_row(
        "SELECT kind, role_globs FROM source WHERE id = ?1",
        [source_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let rules = match globs {
        None => RoleRules::default(),
        Some(json) => {
            let globs: RoleGlobs = serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            RoleRules::new(&globs)?
        }
    };
    Ok((kind, rules))
}

/// Works out the role and its weight again for every document of the
/// source under `rules`, after its globs changed. Only `document` changes:
/// chunks and their full-text rows don't hold the role.
fn rederive_roles(
    conn: &Connection,
    source_id: i64,
    source_kind: &str,
    rules: &RoleRules,
) -> Result<()> {
    let mut select = conn.prepare(
        "SELECT d.id, d.path, t.document_id IS NOT NULL
         FROM document d LEFT JOIN document_text t ON t.document_id = d.id
         WHERE d.source_id = ?1",
    )?;
    let documents = select
        .query_map([source_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut update =
        conn.prepare("UPDATE document SET role = ?2, role_weight = ?3 WHERE id = ?1")?;
    for (id, path, has_text) in documents {
        let role = Role::classify(&path, source_kind, has_text, rules);
        update.execute(params![id, role.as_str(), role.weight()])?;
    }
    Ok(())
}

/// The text to store in `chunk.text`: `None` when `lines`, the document's
/// stored text, holds the chunk's text as its line range.
fn own_text<'a>(lines: Option<&LineStarts<'_>>, chunk: &ChunkRecord<'a>) -> Option<&'a str> {
    let derivable =
        lines.and_then(|l| l.span(chunk.start_line, chunk.end_line)) == Some(chunk.text);
    (!derivable).then_some(chunk.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A spec chunk as (kind, number, anchor, parent's number, strength).
    type SpecRow = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );

    /// A fresh store in its own scratch directory.
    fn store(name: &str) -> (Store, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("codecite-write-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        (Store::open_read_write(&dir.join("corpus.db")).unwrap(), dir)
    }

    fn source(name: &str) -> SourceRecord<'_> {
        SourceRecord {
            name,
            kind: "local",
            url: "/src/app",
            revision: "0123456789abcdef0123456789abcdef01234567",
            is_current: true,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        }
    }

    /// One pinned version of the document `name`.
    fn version<'a>(name: &'a str, sha256: &'a str, is_current: bool) -> SourceRecord<'a> {
        SourceRecord {
            name,
            kind: "document",
            url: "https://www.rfc-editor.org/rfc/rfc9449.html",
            revision: sha256,
            is_current,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        }
    }

    fn document<'a>(path: &'a str, text: &'a str) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: Some("rust"),
            content_hash: text.as_bytes(),
            size_bytes: text.len() as u64,
            dirty: false,
            text: Some(text),
            chunks: vec![ChunkRecord {
                kind: "function",
                start_line: 1,
                end_line: 1,
                text,
                number: None,
                anchor: None,
                title: None,
                parent: None,
                strength: &[],
                symbol: Some(SymbolRecord {
                    id: format!("codecite . app . {path}/validateToken()."),
                    display_name: "validateToken",
                    kind: "function",
                }),
                test: false,
            }],
        }
    }

    fn count(store: &Store, sql: &str) -> i64 {
        store.conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// How many rows of `chunk_fts` match `query`.
    fn matches(store: &Store, query: &str) -> i64 {
        store
            .conn
            .query_row(
                "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH ?1",
                [query],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn upsert_source_keeps_the_id() {
        let (mut store, dir) = store("upsert");
        let id = store.upsert_source(&source("app")).unwrap();
        let mut moved = source("app");
        moved.revision = "fedcba9876543210fedcba9876543210fedcba98";
        assert_eq!(store.upsert_source(&moved).unwrap(), id);
        assert_ne!(store.upsert_source(&source("other")).unwrap(), id);
        let revision: String = store
            .conn
            .query_row("SELECT revision FROM source WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(revision, moved.revision);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_document_stores_chunks_symbols_and_search_rows() {
        let (mut store, dir) = store("write");
        let id = store.upsert_source(&source("app")).unwrap();
        let text = "fn validateToken() {}";
        assert_eq!(
            store
                .write_document(id, &document("src/lib.rs", text))
                .unwrap(),
            1
        );

        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM symbol"), 1);
        assert_eq!(matches(&store, "symbol:validate"), 1);
        assert_eq!(matches(&store, "path:lib"), 1);
        assert_eq!(matches(&store, "terms:token"), 1);
        // Written without a chunker version, it is split again.
        let stored = &store.stored_documents(id).unwrap()["src/lib.rs"];
        assert_eq!(
            stored,
            &StoredDocument {
                content_hash: text.as_bytes().to_vec(),
                chunker_version: 0,
                terms_version: TERMS_VERSION,
            }
        );
        assert!(!stored.is_current(text.as_bytes(), 3));
        store
            .write_split_document(id, &document("src/lib.rs", text), 3)
            .unwrap();
        let stored = &store.stored_documents(id).unwrap()["src/lib.rs"];
        assert_eq!(stored.chunker_version, 3);
        assert!(stored.is_current(text.as_bytes(), 3));
        assert!(!stored.is_current(b"other bytes", 3));
        assert!(!stored.is_current(text.as_bytes(), 4));
        let terms_behind = StoredDocument {
            terms_version: TERMS_VERSION - 1,
            ..stored.clone()
        };
        assert!(!terms_behind.is_current(text.as_bytes(), 3));
        let stored: String = store
            .conn
            .query_row("SELECT text FROM document_text", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, text);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_documents_text_lives_in_its_own_table() {
        let (mut store, dir) = store("document-text");
        let id = store.upsert_source(&source("app")).unwrap();
        let texts = |store: &Store| -> Vec<String> {
            let mut select = store
                .conn
                .prepare("SELECT text FROM document_text ORDER BY document_id")
                .unwrap();
            select
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        assert_eq!(texts(&store), ["fn validateToken() {}"]);
        assert!(store.document_has_text(id, "src/lib.rs").unwrap());
        // Writing it again replaces its text rather than adding a row.
        store
            .write_document(id, &document("src/lib.rs", "fn checkToken() {}"))
            .unwrap();
        assert_eq!(texts(&store), ["fn checkToken() {}"]);
        // A document written without text, as a spec is, keeps no row.
        let mut page = document("src/lib.rs", "fn checkToken() {}");
        page.text = None;
        store.write_document(id, &page).unwrap();
        assert!(texts(&store).is_empty());
        assert!(!store.document_has_text(id, "src/lib.rs").unwrap());
        // Deleting the document, or its source, takes its text with it.
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        store.delete_document(id, "src/lib.rs").unwrap();
        assert!(texts(&store).is_empty());
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        store.delete_sources_except(&[]).unwrap();
        assert!(texts(&store).is_empty());
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_chunk_stores_only_text_its_document_does_not_hold() {
        let (mut store, dir) = store("derive");
        let id = store.upsert_source(&source("app")).unwrap();
        let text = "/// Checks.\r\nfn validate() {\r\n    check();\r\n}\r\n\r\nfn check() {}\n";
        let mut doc = document("src/lib.rs", text);
        let chunk = |start, end, text| ChunkRecord {
            kind: "window",
            start_line: start,
            end_line: end,
            text,
            symbol: None,
            ..doc.chunks[0].clone()
        };
        doc.chunks = vec![
            chunk(1, 4, "/// Checks.\r\nfn validate() {\r\n    check();\r\n}"),
            chunk(6, 6, "fn check() {}"),
            // Text that isn't its lines, as no chunker writes, is kept.
            chunk(2, 2, "fn validate() {}"),
            // So is a range past the last line.
            chunk(7, 7, "gone"),
        ];
        store.write_document(id, &doc).unwrap();
        let own = |store: &Store, sql: &str| -> Vec<Option<String>> {
            let mut stmt = store.conn.prepare(sql).unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(
            own(&store, "SELECT text FROM chunk ORDER BY id"),
            [
                None,
                None,
                Some("fn validate() {}".into()),
                Some("gone".into())
            ]
        );
        // Readers cut the text from the document's.
        let read = own(
            &store,
            "SELECT coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
             FROM chunk c LEFT JOIN document_text t ON t.document_id = c.document_id ORDER BY c.id",
        );
        let written: Vec<Option<String>> =
            doc.chunks.iter().map(|c| Some(c.text.to_owned())).collect();
        assert_eq!(read, written);
        // Terms are split from the text at insert, and stored nowhere else.
        assert_eq!(matches(&store, "terms:checks"), 1);
        let columns = own(&store, "SELECT name FROM pragma_table_info('chunk')");
        assert!(!columns.contains(&Some("terms".into())), "{columns:?}");

        // A spec stores no text of its own, so its chunks keep theirs.
        let spec = store
            .upsert_source(&version("rfc9449", "ff", true))
            .unwrap();
        let mut page = document("rfc9449", "4.3.  Checking DPoP Proofs");
        page.text = None;
        page.chunks[0].symbol = None;
        store.write_document(spec, &page).unwrap();
        assert_eq!(
            own(
                &store,
                &format!(
                    "SELECT c.text FROM chunk c JOIN document d ON d.id = c.document_id
                     WHERE d.source_id = {spec}"
                )
            ),
            [Some("4.3.  Checking DPoP Proofs".into())]
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_document_stores_what_search_ranks_by() {
        let (mut store, dir) = store("rank-inputs");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("tests/lib.rs", "fn validate_Token() {}"))
            .unwrap();
        let (role, weight): (String, f64) = store
            .conn
            .query_row("SELECT role, role_weight FROM document", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(
            (role.as_str(), weight),
            ("test", crate::Role::Test.weight())
        );
        let key: String = store
            .conn
            .query_row("SELECT name_key FROM symbol", [], |row| row.get(0))
            .unwrap();
        assert_eq!(key, "validatetoken");
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Each stored document's (path, role, role weight), by path.
    fn roles(store: &Store) -> Vec<(String, String, f64)> {
        let mut stmt = store
            .conn
            .prepare("SELECT path, role, role_weight FROM document ORDER BY path")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn spec_tests() -> RoleGlobs {
        RoleGlobs {
            test: Some(vec!["spec/**".into()]),
            ..RoleGlobs::default()
        }
    }

    #[test]
    fn a_sources_globs_decide_its_documents_roles() {
        let (mut store, dir) = store("role-globs");
        let globs = spec_tests();
        let id = store
            .upsert_source(&SourceRecord {
                role_globs: Some(&globs),
                ..source("app")
            })
            .unwrap();
        store
            .write_document(id, &document("spec/a.rb", "def a; end"))
            .unwrap();
        store
            .write_document(id, &document("tests/a.rb", "def b; end"))
            .unwrap();
        // The globs replace the test convention: `spec/` is tests, `tests/`
        // isn't.
        assert_eq!(
            roles(&store),
            [
                ("spec/a.rb".into(), "test".into(), Role::Test.weight()),
                ("tests/a.rb".into(), "source".into(), 1.0),
            ]
        );
        let stored: Option<String> = store
            .conn
            .query_row("SELECT role_globs FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored.as_deref(), Some(r#"{"test":["spec/**"]}"#));
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changing_a_sources_globs_re_derives_every_documents_role() {
        let (mut store, dir) = store("role-globs-change");
        let globs = spec_tests();
        let id = store
            .upsert_source(&SourceRecord {
                role_globs: Some(&globs),
                ..source("app")
            })
            .unwrap();
        store
            .write_document(id, &document("spec/a.rb", "def a; end"))
            .unwrap();
        store
            .write_document(id, &document("tests/a.rb", "def b; end"))
            .unwrap();

        // Dropping the globs, without writing either document again, puts
        // the conventions back.
        assert_eq!(store.upsert_source(&source("app")).unwrap(), id);
        assert_eq!(
            roles(&store),
            [
                ("spec/a.rb".into(), "source".into(), 1.0),
                ("tests/a.rb".into(), "test".into(), Role::Test.weight()),
            ]
        );
        let stored: Option<String> = store
            .conn
            .query_row("SELECT role_globs FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, None);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unchanged_globs_leave_stored_roles_alone() {
        let (mut store, dir) = store("role-globs-same");
        let globs = spec_tests();
        let record = SourceRecord {
            role_globs: Some(&globs),
            ..source("app")
        };
        let id = store.upsert_source(&record).unwrap();
        store
            .write_document(id, &document("spec/a.rb", "def a; end"))
            .unwrap();
        // A role changed by hand stays: nothing re-derives it.
        store
            .conn
            .execute("UPDATE document SET role = 'docs', role_weight = 0.8", [])
            .unwrap();
        store.upsert_source(&record).unwrap();
        assert_eq!(roles(&store), [("spec/a.rb".into(), "docs".into(), 0.8)]);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_glob_that_does_not_compile_writes_nothing() {
        let (mut store, dir) = store("role-globs-bad");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("tests/a.rb", "def b; end"))
            .unwrap();
        let bad = RoleGlobs {
            test: Some(vec!["spec/[".into()]),
            ..RoleGlobs::default()
        };
        let err = store
            .upsert_source(&SourceRecord {
                role_globs: Some(&bad),
                url: "/elsewhere",
                ..source("app")
            })
            .unwrap_err();
        assert!(
            matches!(&err, crate::Error::RoleGlob { pattern, .. } if pattern == "spec/["),
            "{err:?}"
        );
        // Neither the source nor its documents changed.
        let url: String = store
            .conn
            .query_row("SELECT url FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(url, "/src/app");
        assert_eq!(
            roles(&store),
            [("tests/a.rb".into(), "test".into(), Role::Test.weight())]
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rewriting_a_document_replaces_its_rows() {
        let (mut store, dir) = store("rewrite");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        let mut doc = document("src/lib.rs", "fn refreshSession() {}");
        doc.chunks[0].symbol.as_mut().unwrap().display_name = "refreshSession";
        store.write_document(id, &doc).unwrap();

        assert_eq!(count(&store, "SELECT count(*) FROM document"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM symbol"), 1);
        assert_eq!(matches(&store, "token"), 0);
        assert_eq!(matches(&store, "refresh"), 1);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Every row a write leaves, without row IDs: documents, chunks,
    /// symbols, and the full-text index's terms by chunk.
    fn written(store: &Store) -> Vec<String> {
        store
            .conn
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS temp.terms
                 USING fts5vocab(main, chunk_fts, 'instance')",
            )
            .unwrap();
        let mut rows = Vec::new();
        for sql in [
            "SELECT path || ' ' || role || ' ' || size_bytes FROM document ORDER BY path",
            "SELECT d.path || ' ' || c.start_line || ' ' || ifnull(c.symbol_id, '')
             FROM chunk c JOIN document d ON d.id = c.document_id ORDER BY d.path, c.start_line",
            "SELECT id || ' ' || display_name FROM symbol ORDER BY id",
            "SELECT d.path || ' ' || t.col || ' ' || t.offset || ' ' || t.term
             FROM temp.terms t JOIN chunk c ON c.id = t.doc JOIN document d ON d.id = c.document_id
             ORDER BY d.path, t.col, t.offset",
        ] {
            let mut stmt = store.conn.prepare(sql).unwrap();
            let found = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
            rows.extend(found.map(Result::unwrap));
        }
        rows
    }

    #[test]
    fn a_batch_writes_what_one_document_at_a_time_writes() {
        let texts = [
            ("src/a.rs", "fn validateToken() {}"),
            ("src/b.rs", "fn refreshSession() {}"),
            ("docs/c.md", "fn backChannel() {}"),
        ];
        let docs: Vec<DocumentRecord<'_>> = texts
            .iter()
            .map(|(path, text)| document(path, text))
            .collect();
        let terms: Vec<ChunkTerms> = docs.iter().map(ChunkTerms::new).collect();

        let (mut alone, alone_dir) = store("batch-alone");
        let id = alone.upsert_source(&source("app")).unwrap();
        for doc in &docs {
            alone.write_document(id, doc).unwrap();
        }
        let (mut batched, batched_dir) = store("batch-batched");
        let id = batched.upsert_source(&source("app")).unwrap();
        let batch: Vec<_> = docs.iter().cloned().zip(&terms).collect();
        let counts = batched.write_split_documents(id, &batch, 0).unwrap();

        assert_eq!(counts, [Some(1), Some(1), Some(1)]);
        assert_eq!(written(&batched), written(&alone));
        assert_eq!(matches(&batched, "refresh"), 1);
        drop((alone, batched));
        fs::remove_dir_all(&alone_dir).unwrap();
        fs::remove_dir_all(&batched_dir).unwrap();
    }

    #[test]
    fn a_row_too_big_skips_only_its_document_in_a_batch() {
        let big = format!("fn huge() {{ {} }}", "x".repeat(4000));
        let (mut store, dir) = store("batch-too-big");
        let id = store.upsert_source(&source("app")).unwrap();
        store.set_length_limit(2000).unwrap();
        let docs = [
            document("src/a.rs", "fn validateToken() {}"),
            document("src/big.rs", &big),
            document("src/b.rs", "fn refreshSession() {}"),
        ];
        let terms: Vec<ChunkTerms> = docs.iter().map(ChunkTerms::new).collect();
        let batch: Vec<_> = docs.iter().cloned().zip(&terms).collect();

        let counts = store.write_split_documents(id, &batch, 0).unwrap();

        assert_eq!(counts, [Some(1), None, Some(1)]);
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM document WHERE path = 'src/big.rs'"
            ),
            0
        );
        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 2);
        assert_eq!(matches(&store, "huge"), 0);
        assert_eq!(matches(&store, "validate OR refresh"), 2);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[should_panic(expected = "the terms of another document")]
    fn terms_from_another_document_are_refused() {
        let (mut store, _dir) = store("batch-mismatch");
        let id = store.upsert_source(&source("app")).unwrap();
        let mut two = document("src/a.rs", "fn validateToken() {}");
        two.chunks.push(two.chunks[0].clone());
        let terms = ChunkTerms::new(&document("src/b.rs", "fn other() {}"));
        let _ = store.write_split_document_with(id, &two, &terms, 0);
    }

    #[test]
    fn a_failed_write_leaves_the_old_document() {
        let (mut store, dir) = store("atomic");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        // Two chunks with one symbol ID break the symbol primary key.
        let mut doc = document("src/lib.rs", "fn refreshSession() {}");
        doc.chunks.push(doc.chunks[0].clone());
        assert!(store.write_document(id, &doc).is_err());

        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 1);
        assert_eq!(matches(&store, "token"), 1);
        assert_eq!(matches(&store, "refresh"), 0);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn delete_document_removes_everything_stored_for_it() {
        let (mut store, dir) = store("delete");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        store
            .write_document(id, &document("src/other.rs", "fn validateToken() {}"))
            .unwrap();
        store.delete_document(id, "src/lib.rs").unwrap();

        assert_eq!(count(&store, "SELECT count(*) FROM document"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM symbol"), 1);
        assert_eq!(matches(&store, "path:lib"), 0);
        assert_eq!(matches(&store, "path:other"), 1);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_freshness_replaces_deletes_and_goes_with_its_source() {
        use crate::freshness::{FileStat, Snapshot, Stat};
        let (mut store, dir) = store("freshness");
        let files = |head: &str| Snapshot {
            head: head.to_owned(),
            files: vec![FileStat {
                path: "src/lib.rs".into(),
                stat: Some(Stat {
                    size: 3,
                    mtime_ns: 7,
                }),
                digest: None,
            }],
            dirs: Vec::new(),
            untracked: vec!["new.rs".into()],
            git_state: String::new(),
        };
        let snapshot = |head: &str| Taken {
            quick: crate::freshness::Quick {
                head: head.repeat(40),
                index_stat: "1 2 3".into(),
                index_digest: String::new(),
            },
            snapshot: files(head),
        };
        let rows = |store: &Store| count(store, "SELECT count(*) FROM source_freshness");
        let quick_rows = |store: &Store| {
            count(
                store,
                "SELECT count(*) FROM meta WHERE key LIKE 'local_freshness:%'",
            )
        };
        let app = store.upsert_source(&source("app")).unwrap();
        let old = store.upsert_source(&source("old")).unwrap();
        store.set_freshness(app, Some(&snapshot("a"))).unwrap();
        store.set_freshness(app, Some(&snapshot("b"))).unwrap();
        store.set_freshness(old, Some(&snapshot("c"))).unwrap();
        assert_eq!(rows(&store), 2);
        assert_eq!(quick_rows(&store), 2);
        let quick: String = store
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [staleness::quick_key(app)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(quick, snapshot("b").quick.encode());
        let (head, files): (String, Vec<u8>) = store
            .conn
            .query_row(
                "SELECT head, files FROM source_freshness WHERE source_id = ?1",
                [app],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(head, "b");
        assert_eq!(files, snapshot("b").snapshot.files_blob());

        store.set_freshness(app, None).unwrap();
        assert_eq!(rows(&store), 1);
        assert_eq!(quick_rows(&store), 1);
        // A deleted source takes both of its records with it.
        store.delete_sources_except(&[app]).unwrap();
        assert_eq!(rows(&store), 0);
        assert_eq!(quick_rows(&store), 0);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn delete_sources_except_drops_the_others() {
        let (mut store, dir) = store("sources");
        for name in ["app", "old"] {
            let id = store.upsert_source(&source(name)).unwrap();
            store
                .write_document(
                    id,
                    &document(&format!("{name}.rs"), "fn validateToken() {}"),
                )
                .unwrap();
        }
        let app = store.upsert_source(&source("app")).unwrap();
        assert_eq!(store.delete_sources_except(&[app]).unwrap(), ["old"]);
        assert_eq!(count(&store, "SELECT count(*) FROM source"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM document"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM symbol"), 1);
        assert_eq!(matches(&store, "path:old"), 0);
        assert!(store.delete_sources_except(&[app]).unwrap().is_empty());
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_dirty_and_indexed_at() {
        let (mut store, dir) = store("dirty");
        let id = store.upsert_source(&source("app")).unwrap();
        store
            .write_document(id, &document("src/lib.rs", "fn validateToken() {}"))
            .unwrap();
        store.set_dirty(id, "src/lib.rs", true).unwrap();
        assert_eq!(count(&store, "SELECT dirty FROM document"), 1);
        store.set_indexed_at(7).unwrap();
        let meta = |key: &str| -> String {
            store
                .conn
                .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        let at = meta("indexed_at");
        assert_eq!(at.len(), "2026-10-20T06:00:00Z".len(), "{at}");
        assert_eq!(meta("max_age_days"), "7");
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn document_lookups_use_an_index() {
        let (store, dir) = store("plan");
        for (sql, index) in [
            (
                "SELECT id FROM chunk WHERE document_id = 1",
                "chunk_document",
            ),
            (
                "DELETE FROM symbol WHERE document_id = 1",
                "symbol_document",
            ),
            ("DELETE FROM edge WHERE evidence_doc = 1", "edge_evidence"),
            (
                "DELETE FROM occurrence WHERE document_id = 1",
                "occurrence_document",
            ),
            // The lookups `ON DELETE` runs for each deleted chunk and symbol.
            ("SELECT id FROM chunk WHERE parent_id = 1", "chunk_parent"),
            ("SELECT id FROM chunk WHERE symbol_id = 'x'", "chunk_symbol"),
            (
                "SELECT id FROM document WHERE source_id = 1",
                "sqlite_autoindex_document_1",
            ),
        ] {
            let plan: Vec<String> = store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |row| row.get(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert!(
                plan.iter().any(|step| step.contains(index)),
                "{sql}: {plan:?}"
            );
        }
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_document_version_is_its_own_source() {
        let (mut store, dir) = store("versions");
        let old = "1".repeat(64);
        let new = "2".repeat(64);
        let first = store
            .upsert_source(&version("rfc9449", &old, false))
            .unwrap();
        let second = store
            .upsert_source(&version("rfc9449", &new, true))
            .unwrap();
        assert_ne!(first, second);
        // The same version again is the same row, with its fields updated.
        let mut obsoleted = version("rfc9449", &old, false);
        obsoleted.obsoleted_by = Some("rfc9999");
        assert_eq!(store.upsert_source(&obsoleted).unwrap(), first);
        let rows: Vec<(String, bool, Option<String>)> = {
            let mut stmt = store
                .conn
                .prepare("SELECT revision, is_current, obsoleted_by FROM source ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(
            rows,
            [
                (old.clone(), false, Some("rfc9999".to_owned())),
                (new.clone(), true, None)
            ]
        );

        // A local source keeps its row when its revision moves.
        let app = store.upsert_source(&source("app")).unwrap();
        let mut moved = source("app");
        moved.revision = "fedcba9876543210fedcba9876543210fedcba98";
        assert_eq!(store.upsert_source(&moved).unwrap(), app);

        assert_eq!(
            store.delete_sources_except(&[second]).unwrap(),
            ["app".to_owned(), format!("rfc9449@sha256:{}", &old[..12])]
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_aliases_replaces_the_stored_ones() {
        let (mut store, dir) = store("aliases");
        // codecite-spec's SpecAliases hands over its aliases normalized.
        store
            .set_aliases([("oidc core", "openid-connect-core-1_0"), ("core", "x")])
            .unwrap();
        store
            .set_aliases([("core", "openid-connect-core-1_0")])
            .unwrap();
        let rows: Vec<(String, String)> = {
            let mut stmt = store.conn.prepare("SELECT alias, name FROM alias").unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(
            rows,
            [("core".to_owned(), "openid-connect-core-1_0".to_owned())]
        );
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn spec_chunks_store_their_number_parent_and_strength() {
        let (mut store, dir) = store("spec");
        let sha = "1".repeat(64);
        let id = store
            .upsert_source(&version("rfc9449", &sha, true))
            .unwrap();
        let chunk = |kind, number, parent, text, strength| ChunkRecord {
            kind,
            start_line: 1,
            end_line: 1,
            text,
            number: Some(number),
            anchor: (kind == "section").then_some("section-4.3"),
            title: (kind == "section").then_some("Checking DPoP Proofs"),
            parent,
            strength,
            symbol: None,
            test: false,
        };
        let doc = DocumentRecord {
            path: "rfc9449",
            language: None,
            content_hash: sha.as_bytes(),
            size_bytes: 10,
            dirty: false,
            text: None,
            chunks: vec![
                chunk(
                    "section",
                    "4.3",
                    None,
                    "4.3. Checking DPoP Proofs",
                    &[Keyword::Must, Keyword::May],
                ),
                chunk("step", "1", Some(0), "1. One DPoP header.", &[]),
            ],
        };
        assert_eq!(store.write_document(id, &doc).unwrap(), 2);

        let rows: Vec<SpecRow> = {
            let mut stmt = store
                .conn
                .prepare(
                    "SELECT c.kind, c.number, c.anchor, p.number, c.strength
                     FROM chunk c LEFT JOIN chunk p ON p.id = c.parent_id ORDER BY c.id",
                )
                .unwrap();
            stmt.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
        };
        assert_eq!(
            rows,
            [
                (
                    "section".to_owned(),
                    "4.3".to_owned(),
                    Some("section-4.3".to_owned()),
                    None,
                    Some("MUST,MAY".to_owned())
                ),
                (
                    "step".to_owned(),
                    "1".to_owned(),
                    None,
                    Some("4.3".to_owned()),
                    None
                ),
            ]
        );
        // Spec chunks are searched as written: "checked" doesn't find
        // "Checking".
        assert_eq!(matches(&store, "dpop"), 2);
        assert_eq!(matches(&store, "checked"), 0);

        // Deleting the source takes the document, both chunks and their
        // full-text rows with it.
        assert_eq!(store.delete_sources_except(&[]).unwrap().len(), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM document"), 0);
        assert_eq!(count(&store, "SELECT count(*) FROM chunk"), 0);
        assert_eq!(matches(&store, "dpop"), 0);
        drop(store);
        fs::remove_dir_all(&dir).unwrap();
    }
}
