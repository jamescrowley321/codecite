//! Indexing a corpus: walk each local source and each git source's clone at
//! its pinned commit, chunk the files whose content changed, split each new document version into its sections and steps,
//! and write them into the store, all in one transaction that publishes the run.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use codecite_core::freshness::Taken;
use codecite_core::{
    ChunkRecord, ChunkTerms, DocumentRecord, Embed, IndexRun, ManifestPin, Retrieval, RoleGlobs,
    RuleScope, RunCounts, ScipDocument, ScipSummary, SourceRecord, Store, SymbolRecord,
};
use sha2::{Digest, Sha256};

use crate::{
    Adapter, CHUNKER_VERSION, Checkout, Chunker, Chunks, Clones, DocumentSource, Error, Fetcher,
    GitSource, GuidanceError, GuidanceRule, GuidanceSource, Language, LocalSource, LocalTree,
    MAX_DOCUMENT_SIZE, Manifest, Result, SkipReason, Source, WalkOptions, decode_scip,
    document::split_document, read_scip_bytes, split_guidance, walk_local,
};
use codecite_spec::{SpecError, SpecSection, split_spec};

/// What an index run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexSummary {
    /// Documents written: new, or with changed content.
    pub written: usize,
    /// Documents left as they were because their content hash is unchanged.
    pub unchanged: usize,
    /// Documents deleted because their file is gone or now skipped.
    pub removed: usize,
    /// Chunks written, over every written document.
    pub chunks: usize,
    /// Document sources downloaded and checked against their pin.
    pub downloaded: usize,
    /// Document sources read from the cache.
    pub cached: usize,
    /// Files not indexed, counted by reason.
    pub skipped: BTreeMap<SkipReason, usize>,
    /// Code files whose nested definitions were partly left inside their
    /// parent because their chunks reached the chunk-byte cap
    /// ([`crate::CHUNK_BYTES_FACTOR`] times the file's size).
    pub flattened: usize,
    /// Manifest sources not indexed, with the reason.
    pub skipped_sources: Vec<(String, &'static str)>,
    /// Sources deleted from the store because the run did not index them.
    pub removed_sources: Vec<String>,
    /// Guidance read from a `path` with no `sha256` pin, whose rules reach
    /// agents whatever the file says now.
    pub unpinned_guidance: Vec<String>,
    /// Document sources with `adapter = "spec"` whose page the spec reader
    /// found in no spec layout, so they are generic documents.
    pub spec_refused: Vec<String>,
    /// Document sources stored as a spec whose manifest no longer names the
    /// spec adapter, as one written before the key existed doesn't, so they
    /// were split as generic documents.
    pub spec_adapter_dropped: Vec<String>,
    /// What each source's SCIP index added, by source name.
    pub scip: Vec<(String, ScipSummary)>,
    /// Sources whose SCIP index has no `scip_sha256` pin, so its symbols and
    /// edges reach agents whatever the file says now.
    pub unpinned_scip: Vec<String>,
    /// How long the run took.
    pub elapsed: Duration,
    /// What the embedding step after the run did: set by the caller from
    /// [`embed_chunks`], which [`index_corpus`] doesn't run.
    pub embeddings: Embeddings,
}

/// What [`embed_chunks`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Embeddings {
    /// Whether it was given a model, so the corpus opts in.
    pub on: bool,
    /// Distinct chunk texts embedded by this run.
    pub embedded: usize,
    /// Current chunks that needed no new vector: their text had one
    /// already, from an earlier run or from another chunk of this one.
    pub reused: usize,
    /// Vectors deleted because no current chunk has their text.
    pub removed: usize,
    /// How long embedding took; zero when it was off.
    pub elapsed: Duration,
}

/// What a run asks of the embedding step, from its manifest's `retrieval`.
#[derive(Clone, Copy)]
pub enum Switch<'a> {
    /// `hybrid` or `dense` (the mode): embed with this model, and record
    /// the model ([`Store::embeddings_model`]) and the mode
    /// ([`Store::retrieval`]) as the corpus's.
    On(&'a dyn Embed, Retrieval),
    /// `bm25`: embed nothing, remove the model record and record `bm25`,
    /// so search no longer reads the vectors that are left.
    Off,
}

/// The most texts [`embed_chunks`] hands the model in one call, so the
/// tokenized batch stays small whatever the corpus's size. The model
/// splits each call again by its own token budget.
pub const EMBED_SLICE: usize = 256;

/// The embedding step, run after [`index_corpus`] has published.
///
/// With [`Switch::On`], every current chunk whose embedding input (its path,
/// heading or symbol, and text) has no vector for the embedder's model
/// is embedded, [`EMBED_SLICE`] texts at a time, and each slice's vectors
/// are stored in their own transaction, so an interrupted run keeps what
/// it embedded and the next run embeds only the rest. A text two chunks
/// share is embedded once. The model and the mode are then recorded as the
/// corpus's; [`Switch::Off`] removes the model record and records `bm25`.
///
/// Whatever the switch, vectors whose text no current chunk has are then
/// deleted, so a vector left in the corpus always belongs to a chunk's
/// current text. Without a model nothing is embedded and the vectors that
/// still match are kept, so switching a corpus back to `bm25` doesn't throw
/// away what an embedding run paid for. A corpus with no vectors is not read at all.
///
/// # Errors
///
/// When the store can't be read or written, the model fails, or it returns
/// another number of vectors than it was given texts. The slices stored
/// before the error stay.
pub fn embed_chunks(store: &mut Store, switch: Switch<'_>) -> Result<Embeddings> {
    store.lock_for_index()?;
    let mut done = Embeddings::default();
    if let Switch::Off = switch {
        store.set_embeddings_model(None)?;
        store.set_retrieval(Retrieval::Bm25)?;
    }
    if let Switch::On(embedder, mode) = switch {
        let started = Instant::now();
        done.on = true;
        let model = embedder.model_id();
        let mut have = store.embedding_hashes(model)?;
        let chunks = store.chunks_to_embed()?;
        // Every current chunk names its vector, filling any a run without
        // embeddings, or one before the column existed, left empty.
        let hashes: Vec<(i64, [u8; 32])> =
            chunks.iter().map(|(id, hash, _)| (*id, *hash)).collect();
        store.set_embed_hashes(&hashes)?;
        drop(hashes);
        let total = chunks.len();
        let todo: Vec<([u8; 32], String)> = chunks
            .into_iter()
            .filter(|(_, hash, _)| have.insert(*hash))
            .map(|(_, hash, text)| (hash, text))
            .collect();
        drop(have);
        for slice in todo.chunks(EMBED_SLICE) {
            let texts: Vec<&str> = slice.iter().map(|(_, text)| text.as_str()).collect();
            let vectors = embedder.embed(&texts)?;
            if vectors.len() != texts.len() {
                return Err(codecite_core::Error::Embed(
                    format!(
                        "model {model} returned {} vectors for {} texts",
                        vectors.len(),
                        texts.len()
                    )
                    .into(),
                )
                .into());
            }
            let rows: Vec<([u8; 32], Vec<i8>)> =
                slice.iter().map(|(hash, _)| *hash).zip(vectors).collect();
            store.put_embeddings(model, &rows)?;
            done.embedded += rows.len();
        }
        done.reused = total - done.embedded;
        store.set_embeddings_model(Some(model))?;
        store.set_retrieval(mode)?;
        done.elapsed = started.elapsed();
    }
    done.removed = store.prune_embeddings()?;
    Ok(done)
}

/// Fetches every document source and git source in `manifest` and indexes
/// them and every local source into `store`.
///
/// Documents are fetched first, from `fetcher`'s cache when they are there,
/// so a document whose bytes don't match its pinned `sha256` stops the run
/// before anything is written. So is each git source's pinned commit, into
/// its clone in `clones`, so a commit the repository lacks stops the run
/// too. A git source is then checked out at its commit and walked like a
/// local checkout, and its files are never `dirty`. Each pinned version of a document is its own
/// source, split into section and step chunks when it is first indexed.
///
/// A file whose content hash matches the stored one is not rewritten, and a
/// stored file that is gone, or is now skipped, is deleted, so re-indexing
/// a git source at a new commit rewrites only the files that changed between
/// the two commits. Sources named in `skip`, which the manifest's policy
/// marks `excluded`, are neither fetched nor indexed, and are reported in
/// [`IndexSummary::skipped_sources`]. Every source the run did not index, a document version no
/// longer pinned included, is then deleted from the store.
///
/// A reindex leaves `store` as a fresh index of the same pins would: the
/// same rows and the same full-text totals, so search ranks alike.
///
/// The run is one publish. It holds the corpus's lock file for its whole
/// length, so a second run fails with [`codecite_core::Error::CorpusLocked`]
/// instead of interleaving its writes, and it makes every write in one
/// transaction, so queries see the old corpus until the run commits and a
/// run that fails, or is killed, leaves it as it was. Each run is recorded
/// in `index_run`, and a published one in `meta.manifest_hash` and each
/// source's `index_run_id`. The published run also records `manifest_path`,
/// the absolute path of the manifest file it read, for the pins check;
/// `None` (a manifest built in memory, as for a work tree) forgets an
/// earlier one.
pub fn index_corpus(
    store: &mut Store,
    manifest: &Manifest,
    manifest_path: Option<&Path>,
    options: &WalkOptions,
    fetcher: &Fetcher,
    clones: &Clones,
    skip: &SkipSet,
) -> Result<IndexSummary> {
    store.lock_for_index()?;
    let run = store.start_run(&IndexRun {
        codecite_version: env!("CARGO_PKG_VERSION"),
        manifest_sha256: &manifest.sha256,
        chunker_version: CHUNKER_VERSION,
    })?;
    let published =
        index_sources(store, manifest, options, fetcher, clones, skip).and_then(|summary| {
            let counts = RunCounts {
                written: summary.written,
                unchanged: summary.unchanged,
                removed: summary.removed,
                chunks: summary.chunks,
            };
            store.publish_run(run, &counts, manifest_path)?;
            Ok(summary)
        });
    published.map_err(
        |err| match store.fail_run(run, &crate::error::error_chain(&err)) {
            Ok(()) => err,
            Err(recording) => Error::RunNotRecorded {
                run: Box::new(err),
                recording,
            },
        },
    )
}

/// Fetches and indexes every source, as [`index_corpus`] describes, inside
/// the run's one transaction.
fn index_sources(
    store: &mut Store,
    manifest: &Manifest,
    options: &WalkOptions,
    fetcher: &Fetcher,
    clones: &Clones,
    skip: &SkipSet,
) -> Result<IndexSummary> {
    let started = Instant::now();
    let mut summary = IndexSummary::default();
    let skipped = |source: &Source| is_skipped(source, skip);
    let mut documents = Vec::new();
    for source in &manifest.sources {
        if let Source::Document(doc) = source
            && !skipped(source)
        {
            let fetched = fetcher.fetch_pinned(doc)?;
            if fetched.from_cache {
                summary.cached += 1;
            } else {
                summary.downloaded += 1;
            }
            documents.push((doc, fetched.bytes));
        }
    }
    // Each guidance document with its bytes and the revision it is cited
    // at: its pin when fetched, the sha256 of the file as read when local.
    let mut guidance = Vec::new();
    for source in &manifest.sources {
        let Source::Guidance(rules) = source else {
            continue;
        };
        if skipped(source) {
            continue;
        }
        if let Some(doc) = rules.as_document() {
            let fetched = fetcher.fetch_pinned(&doc)?;
            if fetched.from_cache {
                summary.cached += 1;
            } else {
                summary.downloaded += 1;
            }
            let split = prepare_guidance(rules, &fetched.bytes)?;
            guidance.push((rules, fetched.bytes, doc.sha256, split));
        } else if let Some(path) = &rules.path {
            let bytes = read_guidance(path)?;
            let revision = crate::fetch::hex(&Sha256::digest(&bytes));
            if rules.sha256.is_none() {
                summary.unpinned_guidance.push(rules.name.clone());
            }
            if let Some(pinned) = rules.sha256.as_ref().filter(|p| **p != revision) {
                return Err(Error::GuidanceChanged {
                    name: rules.name.clone(),
                    path: path.clone(),
                    expected: pinned.clone(),
                    actual: revision,
                });
            }
            // Split and checked before anything is written, so a bad
            // guidance file can't leave the store half updated.
            let split = prepare_guidance(rules, &bytes)?;
            guidance.push((rules, bytes, revision, split));
        }
    }
    // Each code source's SCIP index, by its place in the manifest, read
    // and decoded before anything is written.
    let mut scip: Vec<Option<Vec<ScipDocument>>> = Vec::with_capacity(manifest.sources.len());
    for source in &manifest.sources {
        let (name, path, pin) = match source {
            Source::Git(git) if !skipped(source) => {
                (git_name(git), git.scip.as_ref(), git.scip_sha256.as_ref())
            }
            Source::Local(local) if !skipped(source) => (
                local
                    .name
                    .clone()
                    .unwrap_or_else(|| local.path.display().to_string()),
                local.scip.as_ref(),
                local.scip_sha256.as_ref(),
            ),
            _ => (String::new(), None, None),
        };
        let Some(path) = path else {
            scip.push(None);
            continue;
        };
        let failed = |source| Error::Scip {
            name: name.clone(),
            path: path.clone(),
            source,
        };
        let bytes = read_scip_bytes(path).map_err(failed)?;
        let actual = crate::fetch::hex(&Sha256::digest(&bytes));
        match pin {
            Some(expected) if *expected != actual => {
                return Err(Error::ScipChanged {
                    name,
                    path: path.clone(),
                    expected: expected.clone(),
                    actual,
                });
            }
            Some(_) => {}
            None => summary.unpinned_scip.push(name.clone()),
        }
        scip.push(Some(decode_scip(&bytes).map_err(failed)?));
    }
    for source in &manifest.sources {
        if let Source::Git(git) = source
            && !skipped(source)
        {
            clones.fetch(git)?;
        }
    }
    let aliases = document_aliases(manifest, skip)?;
    let chunker = Chunker::new()?;
    // Everything above only reads; every write from here on is in one
    // transaction, published by `index_corpus`.
    store.begin_publish()?;
    let mut indexed: Vec<String> = Vec::new();
    let mut keep: Vec<i64> = Vec::new();
    // Every source's SCIP layer comes off before any is applied again, so
    // no source, one the manifest no longer lists included, still holds an
    // ID another source's index defines.
    store.clear_all_scip()?;
    for (source, scip) in manifest.sources.iter().zip(&scip) {
        let walked = match source {
            Source::Local(local) if !skipped(source) => {
                // Taken before the walk, so a file edited during the run
                // makes the source stale rather than fresh. A checkout git
                // can't read fails the walk with the clearer error, so the
                // records' own error is raised only after it.
                let snapshot = std::fs::canonicalize(&local.path)
                    .map_err(Error::from)
                    .and_then(|root| Taken::take(&root).map_err(Error::from));
                let tree = walk_local(local, options)?;
                Walked {
                    snapshot: Some(snapshot?),
                    name: source_name(local, &tree),
                    kind: "local",
                    url: tree.root.to_string_lossy().into_owned(),
                    roles: &local.roles,
                    tree,
                    checkout: None,
                }
            }
            Source::Git(git) if !skipped(source) => {
                let (tree, checkout) = walk_git(clones, git, options)?;
                Walked {
                    snapshot: None,
                    name: git_name(git),
                    kind: "git",
                    url: git.url.clone(),
                    roles: &git.roles,
                    tree,
                    checkout: Some(checkout),
                }
            }
            Source::Local(local) => {
                let name = local
                    .name
                    .clone()
                    .unwrap_or_else(|| local.path.display().to_string());
                summary
                    .skipped_sources
                    .push((name, "excluded by the manifest's policy"));
                continue;
            }
            Source::Git(git) => {
                summary
                    .skipped_sources
                    .push((git_name(git), "excluded by the manifest's policy"));
                continue;
            }
            Source::Document(doc) => {
                if skipped(source) {
                    summary
                        .skipped_sources
                        .push((doc.name.clone(), "excluded by the manifest's policy"));
                }
                continue;
            }
            Source::Guidance(rules) => {
                if skipped(source) {
                    summary
                        .skipped_sources
                        .push((rules.name.clone(), "excluded by the manifest's policy"));
                }
                continue;
            }
        };
        if indexed.contains(&walked.name) {
            return Err(Error::DuplicateSource { name: walked.name });
        }
        let source_id = index_tree(store, &chunker, threads(), &walked, &mut summary)?;
        store.set_freshness(source_id, walked.snapshot.as_ref())?;
        // After the source's documents, so SCIP definitions find the
        // tree-sitter symbols they replace; a source without an index has
        // the last run's SCIP layer undone.
        match scip {
            Some(documents) => {
                let written = store.write_scip(source_id, documents)?;
                summary.scip.push((walked.name.clone(), written));
            }
            None => store.clear_scip(source_id)?,
        }
        keep.push(source_id);
        indexed.push(walked.name);
    }
    for (doc, bytes) in &documents {
        // A document's versions share its name, but no other source may.
        if indexed.contains(&doc.name) {
            return Err(Error::DuplicateSource {
                name: doc.name.clone(),
            });
        }
        keep.push(index_document(store, doc, bytes, &mut summary)?);
    }
    for (rules, bytes, revision, split) in &guidance {
        // Guidance is stored as a document, so its name may be no other
        // source's.
        if indexed.contains(&rules.name) || documents.iter().any(|(d, _)| d.name == rules.name) {
            return Err(Error::DuplicateSource {
                name: rules.name.clone(),
            });
        }
        indexed.push(rules.name.clone());
        keep.push(index_guidance(
            store,
            rules,
            bytes,
            revision,
            split,
            &mut summary,
        )?);
    }
    summary.removed_sources = store.delete_sources_except(&keep)?;
    store.set_aliases(aliases.iter())?;
    store.set_indexed_at_and_settings(
        manifest.max_age_days,
        manifest.max_results,
        manifest.freshness_check,
    )?;
    summary.elapsed = started.elapsed();
    Ok(summary)
}

/// The aliases of every document the run indexes. An alias that names two
/// documents is [`Error::DuplicateAlias`], found before anything is written.
fn document_aliases(manifest: &Manifest, skip: &SkipSet) -> Result<codecite_spec::SpecAliases> {
    let mut aliases = codecite_spec::SpecAliases::new();
    for source in &manifest.sources {
        let (name, names) = match source {
            Source::Document(doc) => (&doc.name, &doc.aliases),
            Source::Guidance(rules) => (&rules.name, &rules.aliases),
            _ => continue,
        };
        if is_skipped(source, skip) {
            continue;
        }
        for alias in names {
            match aliases.get(alias) {
                Some(first) if first != name => {
                    return Err(Error::DuplicateAlias {
                        alias: alias.clone(),
                        first: first.into(),
                        second: name.clone(),
                    });
                }
                _ => aliases.insert(alias, name),
            }
        }
    }
    Ok(aliases)
}

/// The sources an index run skips, each as its `(kind, name)`: `kind` as
/// [`Source::kind`] gives it, `name` as the manifest writes it.
pub type SkipSet = BTreeSet<(String, String)>;

/// Whether `source` is one the run skips: its kind and manifest name are a
/// pair in `skip`, so a source of another kind with the same name is still
/// indexed. An unnamed source is never skipped; the policy refuses to
/// exclude one.
fn is_skipped(source: &Source, skip: &SkipSet) -> bool {
    source
        .name()
        .is_some_and(|name| skip.contains(&(source.kind().to_string(), name.to_string())))
}

/// The manifest's `name`, else the checkout directory's name.
fn source_name(local: &LocalSource, tree: &LocalTree) -> String {
    local.name.clone().unwrap_or_else(|| {
        tree.root
            .file_name()
            .map_or_else(|| "local".to_owned(), |n| n.to_string_lossy().into_owned())
    })
}

/// The revisions the manifest pins, under the names an index run stores
/// their sources by: each git source's commit, each document version's
/// sha256, and each pinned guidance file's. A local source, an unpinned
/// guidance file and a source named in `skip` pin nothing.
pub fn pins(manifest: &Manifest, skip: &SkipSet) -> Vec<ManifestPin> {
    let pin = |source: String, revision: &str| ManifestPin {
        source,
        revision: revision.to_owned(),
    };
    manifest
        .sources
        .iter()
        .filter(|source| !is_skipped(source, skip))
        .filter_map(|source| match source {
            Source::Git(git) => Some(pin(git_name(git), &git.commit)),
            Source::Document(doc) => Some(pin(doc.name.clone(), &doc.sha256)),
            Source::Guidance(rules) => rules
                .sha256
                .as_deref()
                .map(|sha256| pin(rules.name.clone(), sha256)),
            _ => None,
        })
        .collect()
}

/// The most bytes [`manifest_pins`] reads of a manifest. A real one is a
/// few KiB.
pub const MAX_MANIFEST_SIZE: u64 = 1024 * 1024;

/// [`pins`] of the manifest at `path`, or `None` when it can't be read or
/// parsed: the [`PinReader`](codecite_core::PinReader) the freshness check
/// uses.
///
/// The path comes from the corpus file, which may not be the user's own,
/// so it must be absolute and name a regular file (never a FIFO or device
/// that would block or never end) of at most [`MAX_MANIFEST_SIZE`], and the
/// read itself stops past that. A path that names no regular file is never
/// opened; the open is non-blocking and the opened handle is checked again,
/// so a FIFO swapped in after the first check can't hang the caller.
pub fn manifest_pins(path: &Path) -> Option<Vec<ManifestPin>> {
    manifest_pins_skipping(path, |_| Some(BTreeSet::new()))
}

/// [`manifest_pins`], leaving out the sources `skipped` names when given
/// the manifest's text, or `None` when it refuses the text.
pub fn manifest_pins_skipping(
    path: &Path,
    skipped: fn(&str) -> Option<SkipSet>,
) -> Option<Vec<ManifestPin>> {
    use std::io::Read as _;

    if !path.is_absolute() {
        return None;
    }
    let file = open_regular(path)?;
    let mut text = String::new();
    file.take(MAX_MANIFEST_SIZE + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_MANIFEST_SIZE {
        return None;
    }
    let manifest = Manifest::parse(&text).ok()?;
    Some(pins(&manifest, &skipped(&text)?))
}

/// Opens `path` for reading when it names a regular file, else `None`.
///
/// Opening can act on what the path names: it releases a writer waiting on
/// a FIFO, can make a tty the caller's controlling terminal, rewinds a
/// tape. So a path whose metadata is not a regular file's is never opened.
/// That check and the open are two steps, so the open handle is checked
/// again, and that is the check that decides; the open is `O_NONBLOCK` and
/// `O_NOCTTY` on Unix, so a FIFO or tty swapped in between can neither
/// block the open nor become the controlling terminal. Symlinks are
/// followed, as for any manifest path a user gives. A regular file reads
/// the same either way.
fn open_regular(path: &Path) -> Option<std::fs::File> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    open_checked(path)
}

/// The open and the check on the handle that [`open_regular`] makes after
/// its path check: what a FIFO swapped in after that check meets.
fn open_checked(path: &Path) -> Option<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

/// The manifest's `name`, else the URL's last path segment without `.git`:
/// `identity-model` for `https://github.com/acme/identity-model.git`.
fn git_name(git: &GitSource) -> String {
    git.name.clone().unwrap_or_else(|| {
        let url = git.url.trim_end_matches('/');
        let last = url.rsplit(['/', ':']).next().unwrap_or(url);
        let stem = last.strip_suffix(".git").unwrap_or(last);
        if stem.is_empty() { "git" } else { stem }.to_owned()
    })
}

/// Checks a git source out at its pinned commit and walks the clone. The
/// work tree is exactly the commit, so no file is `dirty`. The returned
/// [`Checkout`] holds the clone's lock; files are read from the tree while
/// it lives.
fn walk_git(
    clones: &Clones,
    git: &GitSource,
    options: &WalkOptions,
) -> Result<(LocalTree, Checkout)> {
    let locked = clones.checkout(git)?;
    let checkout = LocalSource {
        name: git.name.clone(),
        path: locked.path().to_owned(),
        include: git.include.clone(),
        exclude: git.exclude.clone(),
        scip: None,
        scip_sha256: None,
        roles: git.roles.clone(),
        include_generated: git.include_generated,
        max_file_size: git.max_file_size,
    };
    let mut tree = walk_local(&checkout, options)?;
    for file in &mut tree.files {
        file.dirty = false;
    }
    Ok((tree, locked))
}

/// A local or git source, walked and ready to write.
struct Walked<'a> {
    /// The name results cite.
    name: String,
    /// `local` or `git`.
    kind: &'static str,
    /// The checkout's root for a local source, the repository URL for a git
    /// source.
    url: String,
    /// The source's role globs, which replace the path conventions.
    roles: &'a RoleGlobs,
    /// A local source's freshness records, taken before the walk: the
    /// quick one queries check the checkout against, and the snapshot
    /// `--if-stale` does. `None` for a git source, whose pinned commit
    /// can't change under it.
    snapshot: Option<Taken>,
    /// The walk. Its HEAD is the commit results cite: a local checkout's
    /// HEAD, or a git source's pinned commit.
    tree: LocalTree,
    /// A git source's clone, locked until every file is read, so another
    /// run can't check out a different commit under this one.
    #[expect(dead_code, reason = "held for its lock, never read")]
    checkout: Option<Checkout>,
}

/// Writes one walked source into the store and returns its ID.
///
/// Files are read, checked and split on up to `threads` threads, each with
/// a fork of `chunker`, and written on this one in path order, so the
/// corpus is the same on any number of threads (#401).
fn index_tree(
    store: &mut Store,
    chunker: &Chunker,
    threads: usize,
    walked: &Walked<'_>,
    summary: &mut IndexSummary,
) -> Result<i64> {
    let (name, tree) = (walked.name.as_str(), &walked.tree);
    let source_id = store.upsert_source(&SourceRecord {
        name,
        kind: walked.kind,
        url: &walked.url,
        revision: &tree.head,
        is_current: true,
        obsoleted_by: None,
        updated_by: None,
        // An unconfigured source stores no globs, so it keeps the conventions.
        role_globs: (!walked.roles.is_default()).then_some(walked.roles),
    })?;
    for (reason, count) in tree.skip_counts() {
        *summary.skipped.entry(reason).or_default() += count;
    }

    let stored = store.stored_documents(source_id)?;
    let mut kept = HashSet::new();
    let mut batch = Batch::default();
    let workers = (0..threads.clamp(1, tree.files.len().max(1)))
        .map(|_| chunker.fork())
        .collect();
    crate::parallel::ordered(
        &tree.files,
        workers,
        SPLIT_WINDOW,
        |file| file.size,
        |chunker, file| prepare_file(chunker, tree, &stored, name, file),
        |file, prepared| {
            match prepared? {
                Prepared::Skipped(reason) => {
                    *summary.skipped.entry(reason).or_default() += 1;
                }
                Prepared::Unchanged => {
                    store.set_dirty(source_id, &file.path, file.dirty)?;
                    kept.insert(file.path.as_str());
                    summary.unchanged += 1;
                }
                Prepared::Split(split) => {
                    summary.flattened += usize::from(split.flattened);
                    batch.bytes += split.text.len();
                    batch.files.push((file, split));
                    if batch.is_full() {
                        batch.write(store, source_id, summary, &mut kept)?;
                    }
                }
            }
            Ok::<_, Error>(())
        },
    )?;
    batch.write(store, source_id, summary, &mut kept)?;

    for path in stored.keys().filter(|p| !kept.contains(p.as_str())) {
        store.delete_document(source_id, path)?;
        summary.removed += 1;
    }
    Ok(source_id)
}

/// Split files waiting to be written together, in path order: one
/// savepoint for many documents, so `chunk_fts` moves its pending terms to
/// disk once for them all.
#[derive(Default)]
struct Batch<'a> {
    files: Vec<(&'a crate::LocalFile, Box<SplitFile>)>,
    /// The files' text, in bytes.
    bytes: usize,
}

impl<'a> Batch<'a> {
    /// The most files, and the most bytes of their text, in one batch.
    const FILES: usize = 256;
    const BYTES: usize = 8 << 20;

    fn is_full(&self) -> bool {
        self.files.len() >= Self::FILES || self.bytes >= Self::BYTES
    }

    /// Writes the batch and empties it. A file with a row too big for
    /// SQLite (its limit is 1 GB, and a chunk's search terms can run to
    /// twice its text) is skipped, and the rest of the run goes on.
    fn write(
        &mut self,
        store: &mut Store,
        source_id: i64,
        summary: &mut IndexSummary,
        kept: &mut HashSet<&'a str>,
    ) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        let documents: Vec<(DocumentRecord<'_>, &ChunkTerms)> = self
            .files
            .iter()
            .map(|(file, split)| (split.record(file), &split.terms))
            .collect();
        let written = store.write_split_documents(source_id, &documents, CHUNKER_VERSION)?;
        drop(documents);
        for ((file, _), chunks) in self.files.drain(..).zip(written) {
            match chunks {
                Some(chunks) => {
                    summary.chunks += chunks;
                    summary.written += 1;
                    kept.insert(file.path.as_str());
                }
                None => *summary.skipped.entry(SkipReason::Oversized).or_default() += 1,
            }
        }
        self.bytes = 0;
        Ok(())
    }
}

/// How many threads split a source's files: one per core. The corpus is
/// the same on any number, so it is no setting.
fn threads() -> usize {
    #[cfg(test)]
    if let Some(threads) = tests::THREADS.get() {
        return threads;
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

/// How far the threads that split files may run ahead of the one writing
/// them: at most this many files, of at most this many bytes between them
/// (a larger file still goes, alone). Their text, chunks and terms are
/// what an index run holds in memory beyond the store's own.
const SPLIT_WINDOW: crate::parallel::Window = crate::parallel::Window {
    items: 4096,
    weight: 128 << 20,
};

/// What [`prepare_file`] made of one walked file.
enum Prepared {
    /// Not indexed, for this reason.
    Skipped(SkipReason),
    /// Stored already, from the same bytes, by this chunker and these terms
    /// rules.
    Unchanged,
    /// Read and split, ready to write.
    Split(Box<SplitFile>),
}

/// A file read and split off the writer's thread: everything its
/// [`DocumentRecord`] borrows, and its full-text rows.
struct SplitFile {
    text: String,
    hash: Vec<u8>,
    language: Option<&'static str>,
    /// Whether the chunk-byte cap left a nested definition in its parent.
    flattened: bool,
    chunks: Vec<SplitChunk>,
    terms: ChunkTerms,
}

/// A [`Chunk`](crate::Chunk) that owns its parts, its text as a span of its
/// file's.
struct SplitChunk {
    kind: crate::ChunkKind,
    start_line: u32,
    end_line: u32,
    /// The chunk's text: the bytes at this span of the file's text.
    text: std::ops::Range<usize>,
    /// The symbol's SCIP ID, display name and kind.
    symbol: Option<(String, String, crate::SymbolKind)>,
    title: Option<String>,
    anchor: Option<String>,
    /// Whether it is test code inside its file ([`Chunk::test`](crate::Chunk::test)).
    test: bool,
}

impl SplitFile {
    /// The record to write, borrowing this file's parts.
    fn record<'a>(&'a self, file: &'a crate::LocalFile) -> DocumentRecord<'a> {
        DocumentRecord {
            path: &file.path,
            language: self.language,
            content_hash: &self.hash,
            size_bytes: self.text.len() as u64,
            dirty: file.dirty,
            text: Some(&self.text),
            chunks: self
                .chunks
                .iter()
                .map(|c| ChunkRecord {
                    kind: c.kind.as_str(),
                    start_line: c.start_line,
                    end_line: c.end_line,
                    text: &self.text[c.text.clone()],
                    number: None,
                    anchor: c.anchor.as_deref(),
                    title: c.title.as_deref(),
                    parent: None,
                    strength: &[],
                    symbol: c.symbol.as_ref().map(|(id, name, kind)| SymbolRecord {
                        id: id.clone(),
                        display_name: name,
                        kind: kind.as_str(),
                    }),
                    test: c.test,
                })
                .collect(),
        }
    }
}

/// Reads one walked file and, unless it is skipped or stored already,
/// splits it and works out its full-text rows: the part of an index run
/// that needs no store, so it runs on every core.
fn prepare_file(
    chunker: &mut Chunker,
    tree: &LocalTree,
    stored: &std::collections::HashMap<String, codecite_core::StoredDocument>,
    source: &str,
    file: &crate::LocalFile,
) -> Result<Prepared> {
    let bytes = match read(&tree.root, &file.path, tree.max_file_size)? {
        Read::Bytes(bytes) => bytes,
        Read::Gone => return Ok(Prepared::Skipped(SkipReason::Deleted)),
        Read::TooBig => return Ok(Prepared::Skipped(SkipReason::Oversized)),
    };
    // Checked before the hash, so a stored file that became minified
    // is removed like any other newly skipped file.
    if !file.exempt && crate::walk::is_minified(&file.path, &bytes) {
        return Ok(Prepared::Skipped(SkipReason::Minified));
    }
    let hash = Sha256::digest(&bytes);
    if stored
        .get(&file.path)
        .is_some_and(|old| old.is_current(&hash, CHUNKER_VERSION))
    {
        return Ok(Prepared::Unchanged);
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Prepared::Skipped(SkipReason::NonUtf8Content));
    };
    let Chunks { chunks, flattened } = chunker.chunk_file(&file.path, &text);
    let chunks: Vec<SplitChunk> = chunks
        .into_iter()
        .map(|c| SplitChunk {
            kind: c.kind,
            start_line: c.start_line,
            end_line: c.end_line,
            text: span(&text, c.text),
            symbol: c.symbol.map(|s| {
                let id = s.scip_id(source, &file.path);
                (id, s.name, s.kind)
            }),
            title: c.title,
            anchor: c.anchor,
            test: c.test,
        })
        .collect();
    let mut split = SplitFile {
        language: Language::detect(&file.path, &text).map(Language::name),
        text,
        hash: hash.to_vec(),
        flattened,
        chunks,
        terms: ChunkTerms::default(),
    };
    split.terms = ChunkTerms::new(&split.record(file));
    Ok(Prepared::Split(Box::new(split)))
}

/// Where `part`, a slice of `text`, sits in it.
///
/// # Panics
///
/// When `part` isn't a slice of `text`: every chunk's text is a slice of
/// its file's, which [`Chunk`](crate::Chunk)'s lifetime only suggests.
fn span(text: &str, part: &str) -> std::ops::Range<usize> {
    if part.is_empty() {
        return 0..0;
    }
    let start = (part.as_ptr() as usize).wrapping_sub(text.as_ptr() as usize);
    let range = start..start.wrapping_add(part.len());
    assert!(
        range.start <= range.end && range.end <= text.len(),
        "a chunk's text outside its file's"
    );
    range
}

/// Writes one pinned document version into the store and returns its
/// source's ID.
///
/// The source row is updated on every run, since `current` and the
/// relations live in the manifest. The document is split and written only
/// when it isn't stored yet: its revision is its content's hash, so a
/// stored version can't have changed.
fn index_document(
    store: &mut Store,
    doc: &DocumentSource,
    bytes: &[u8],
    summary: &mut IndexSummary,
) -> Result<i64> {
    let source_id = store.upsert_source(&SourceRecord {
        name: &doc.name,
        kind: "document",
        url: &doc.url,
        revision: &doc.sha256,
        is_current: doc.current,
        obsoleted_by: doc.obsoleted_by.as_deref(),
        updated_by: doc.updated_by.as_deref(),
        role_globs: None,
    })?;
    // A spec gives no rules, even when the same version was guidance.
    store.clear_guidance(source_id)?;
    // A document source holds one document, stored under its name.
    let path = doc.name.as_str();
    let hash = Sha256::digest(bytes);
    // How this run splits the page: through the spec reader only when the
    // manifest names it, and then only when the page is in a spec layout.
    let wants_spec = match doc.adapter {
        Some(Adapter::Spec) => true,
        None => false,
    };
    // The same bytes split the same way by the same chunker are left as
    // they are, unless the version was stored as guidance (Markdown with no
    // text of its own, split into rules) or by the other splitter: a spec
    // keeps no text, a generic document keeps its own.
    let stored_as_spec = if store
        .stored_documents(source_id)?
        .get(path)
        .is_some_and(|old| old.is_current(&hash, CHUNKER_VERSION))
        && !stored_as_guidance(store, source_id, path)?
    {
        Some(!store.document_has_text(source_id, path)?)
    } else {
        None
    };
    if stored_as_spec == Some(wants_spec) {
        summary.unchanged += 1;
        return Ok(source_id);
    }
    let hex = crate::fetch::hex(&hash);
    // Stored generic because the spec reader refused these bytes before:
    // it would again, so the page isn't read.
    if wants_spec
        && stored_as_spec == Some(false)
        && store.adapter_refused(SPEC_ADAPTER, &hex, CHUNKER_VERSION)?
    {
        summary.spec_refused.push(doc.name.clone());
        summary.unchanged += 1;
        return Ok(source_id);
    }
    if stored_as_spec == Some(true) && !wants_spec {
        summary.spec_adapter_dropped.push(doc.name.clone());
    }

    let page = std::str::from_utf8(bytes).map_err(|_| Error::DocumentNotUtf8 {
        name: doc.name.clone(),
    })?;
    let spec = if wants_spec {
        #[cfg(test)]
        SPEC_READS.set(SPEC_READS.get() + 1);
        match split_spec(page) {
            Ok(spec) => Some(spec),
            // The manifest named the adapter, so a page in no layout it
            // reads is reported, and remembered so the next run needn't
            // read it to know.
            Err(SpecError::UnknownFormat) => {
                store.set_adapter_refused(SPEC_ADAPTER, &hex, CHUNKER_VERSION)?;
                summary.spec_refused.push(doc.name.clone());
                None
            }
            Err(source) => {
                return Err(Error::SpecRead {
                    name: doc.name.clone(),
                    source,
                });
            }
        }
    } else {
        None
    };
    // The spec adapter on a page in no spec layout: generic, as stored.
    if spec.is_none() && stored_as_spec == Some(false) {
        summary.unchanged += 1;
        return Ok(source_id);
    }
    let written = match spec {
        Some(spec) => {
            let step_numbers: Vec<Vec<String>> = spec
                .sections
                .iter()
                .map(|s| s.steps.iter().map(|step| step.number.to_string()).collect())
                .collect();
            store.write_split_document(
                source_id,
                &DocumentRecord {
                    path,
                    language: None,
                    content_hash: hash.as_slice(),
                    size_bytes: bytes.len() as u64,
                    dirty: false,
                    // A spec's text is its sections and steps.
                    text: None,
                    chunks: spec_chunks(&spec.sections, &step_numbers),
                },
                CHUNKER_VERSION,
            )?
        }
        // Any other page is split at its own headings, like a file in a
        // repository, and keeps the text its lines count in.
        None => {
            let generic = split_document(page, &doc.url);
            store.write_split_document(
                source_id,
                &DocumentRecord {
                    path,
                    language: Some(generic.format.as_str()),
                    content_hash: hash.as_slice(),
                    size_bytes: bytes.len() as u64,
                    dirty: false,
                    text: Some(&generic.text),
                    chunks: generic
                        .chunks()
                        .iter()
                        .map(|c| ChunkRecord {
                            kind: c.kind.as_str(),
                            start_line: c.start_line,
                            end_line: c.end_line,
                            text: c.text,
                            number: None,
                            anchor: c.anchor.as_deref(),
                            title: c.title.as_deref(),
                            parent: None,
                            strength: &[],
                            symbol: None,
                            test: false,
                        })
                        .collect(),
                },
                CHUNKER_VERSION,
            )?
        }
    };
    summary.chunks += written;
    summary.written += 1;
    Ok(source_id)
}

/// The adapter name [`Store::set_adapter_refused`] records the spec
/// reader's refusals under, as the manifest names it.
const SPEC_ADAPTER: &str = "spec";

#[cfg(test)]
thread_local! {
    /// How many times this thread's index runs read a page with the spec
    /// reader.
    static SPEC_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the document at `path` in the source was stored as guidance:
/// Markdown split into rules, with no text of its own.
fn stored_as_guidance(store: &Store, source_id: i64, path: &str) -> Result<bool> {
    Ok(store
        .document_language(source_id, path)?
        .flatten()
        .as_deref()
        == Some(Language::Markdown.name())
        && !store.document_has_text(source_id, path)?)
}

/// Writes one guidance document into the store as a document version of
/// its own, marks it guidance, and stores each rule's scope. Returns its
/// source's ID.
///
/// The document is split on every run, since its rules' scopes come from
/// the manifest as well as from the text, but written only when its bytes
/// changed. A rule's scope is the manifest's `rules."<number>"`, else its
/// own comment's, else its parent rule's, else the manifest's `scope`.
fn index_guidance(
    store: &mut Store,
    rules: &GuidanceSource,
    bytes: &[u8],
    revision: &str,
    split: &[GuidanceRule],
    summary: &mut IndexSummary,
) -> Result<i64> {
    let name = rules.name.as_str();
    let url = match (&rules.url, &rules.path) {
        (Some(url), _) => url.clone(),
        (None, Some(path)) => path.to_string_lossy().into_owned(),
        (None, None) => String::new(),
    };
    let source_id = store.upsert_source(&SourceRecord {
        name,
        kind: "document",
        url: &url,
        revision,
        is_current: true,
        obsoleted_by: None,
        updated_by: None,
        role_globs: None,
    })?;
    let hash = Sha256::digest(bytes);
    let sections: Vec<SpecSection> = split.iter().map(|r| r.section.clone()).collect();
    // A version stored as a spec or a generic document with the same bytes
    // was split another way, so it is split again.
    if store
        .stored_documents(source_id)?
        .get(name)
        .is_some_and(|old| old.is_current(&hash, CHUNKER_VERSION))
        && stored_as_guidance(store, source_id, name)?
    {
        summary.unchanged += 1;
    } else {
        let no_steps = vec![Vec::new(); sections.len()];
        let document = DocumentRecord {
            path: name,
            language: Some(Language::Markdown.name()),
            content_hash: hash.as_slice(),
            size_bytes: bytes.len() as u64,
            dirty: false,
            // As for a spec, the rules are its text.
            text: None,
            chunks: spec_chunks(&sections, &no_steps),
        };
        summary.chunks += store.write_split_document(source_id, &document, CHUNKER_VERSION)?;
        summary.written += 1;
    }

    let mut effective: Vec<RuleScope> = Vec::with_capacity(split.len());
    for rule in split {
        let scope = rules
            .rules
            .get(&rule.section.number)
            .or(rule.scope.as_ref())
            .or_else(|| rule.section.parent.map(|p| &effective[p]))
            .unwrap_or(&rules.scope)
            .clone();
        effective.push(scope);
    }
    let scopes: Vec<(&str, &RuleScope)> = split
        .iter()
        .zip(&effective)
        .filter(|(_, scope)| !scope.is_empty())
        .map(|(rule, scope)| (rule.section.number.as_str(), scope))
        .collect();
    store.set_guidance(source_id, &scopes)?;
    Ok(source_id)
}

/// Splits a guidance document into its rules and checks them against the
/// manifest: its `rules."<n>"` must each name a rule, and each rule's own
/// scope must hold valid globs, languages and imports.
fn prepare_guidance(rules: &GuidanceSource, bytes: &[u8]) -> Result<Vec<GuidanceRule>> {
    let name = rules.name.as_str();
    let guidance_error = |source| Error::Guidance {
        name: name.to_owned(),
        source,
    };
    let text = std::str::from_utf8(bytes).map_err(|_| Error::DocumentNotUtf8 {
        name: name.to_owned(),
    })?;
    let split = split_guidance(text).map_err(guidance_error)?;
    for number in rules.rules.keys() {
        if !split.iter().any(|r| &r.section.number == number) {
            return Err(Error::UnknownRule {
                name: name.to_owned(),
                number: number.clone(),
            });
        }
    }
    for rule in &split {
        if let Some(Err(message)) = rule.scope.as_ref().map(RuleScope::check) {
            return Err(guidance_error(GuidanceError::Scope {
                number: rule.section.number.clone(),
                message,
            }));
        }
    }
    Ok(split)
}

/// Reads a local guidance file: a regular file, so a FIFO or device can't
/// block the run, of at most [`MAX_DOCUMENT_SIZE`], the cap fetched
/// documents have, with the read itself stopped past it.
fn read_guidance(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read as _;

    let refuse = |message: &str| Error::ReadFile {
        path: path.to_owned(),
        source: io::Error::other(message.to_owned()),
    };
    let read_error = |source| Error::ReadFile {
        path: path.to_owned(),
        source,
    };
    if !std::fs::metadata(path).map_err(read_error)?.is_file() {
        return Err(refuse("not a regular file"));
    }
    let file = std::fs::File::open(path).map_err(read_error)?;
    if !file.metadata().map_err(read_error)?.is_file() {
        return Err(refuse("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_DOCUMENT_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 > MAX_DOCUMENT_SIZE {
        return Err(refuse("larger than the 16 MiB a guidance document may be"));
    }
    Ok(bytes)
}

/// Each section's chunk followed by its steps' chunks. A section names its
/// enclosing section's chunk as its parent, and a step its section's.
fn spec_chunks<'a>(
    sections: &'a [SpecSection],
    step_numbers: &'a [Vec<String>],
) -> Vec<ChunkRecord<'a>> {
    let mut chunks = Vec::new();
    // The chunk index of each section, by section index. A parent comes
    // before its subsections, so its index is always known here.
    let mut section_chunks = Vec::with_capacity(sections.len());
    for (section, numbers) in sections.iter().zip(step_numbers) {
        let index = chunks.len();
        section_chunks.push(index);
        chunks.push(ChunkRecord {
            kind: "section",
            start_line: section.start_line,
            end_line: section.end_line,
            text: &section.text,
            number: Some(&section.number),
            anchor: Some(&section.anchor),
            title: Some(&section.title),
            parent: section.parent.and_then(|p| section_chunks.get(p).copied()),
            strength: &section.strength,
            symbol: None,
            test: false,
        });
        for (step, number) in section.steps.iter().zip(numbers) {
            chunks.push(ChunkRecord {
                kind: "step",
                start_line: step.start_line,
                end_line: step.end_line,
                text: &step.text,
                number: Some(number),
                anchor: None,
                title: None,
                parent: Some(index),
                strength: &step.strength,
                symbol: None,
                test: false,
            });
        }
    }
    chunks
}

/// Reads a walked file, or `None` when it was deleted after the walk.
/// What reading a walked file found.
enum Read {
    Bytes(Vec<u8>),
    /// Deleted since the walk.
    Gone,
    /// Grew past the source's `max_file_size` since the walk.
    TooBig,
}

/// Reads a walked file, never more than `max` bytes of it.
fn read(root: &Path, path: &str, max: u64) -> Result<Read> {
    use std::io::Read as _;

    let failed = |source| Error::ReadFile {
        path: root.join(path),
        source,
    };
    let file = match std::fs::File::open(root.join(path)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Read::Gone),
        Err(source) => return Err(failed(source)),
    };
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok(if bytes.len() as u64 > max {
        Read::TooBig
    } else {
        Read::Bytes(bytes)
    })
}

impl fmt::Display for IndexSummary {
    /// The summary `codecite index` prints, one fact per line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "documents: {} written, {} unchanged, {} removed",
            self.written, self.unchanged, self.removed
        )?;
        writeln!(f, "chunks: {} written", self.chunks)?;
        if self.downloaded + self.cached > 0 {
            writeln!(
                f,
                "fetched: {} downloaded, {} from the cache",
                self.downloaded, self.cached
            )?;
        }
        if !self.skipped.is_empty() {
            let parts: Vec<String> = self
                .skipped
                .iter()
                .map(|(reason, count)| format!("{count} {}", reason.label()))
                .collect();
            writeln!(f, "skipped: {}", parts.join(", "))?;
        }
        if self.flattened > 0 {
            writeln!(
                f,
                "flattened: {} files past the chunk-byte cap",
                self.flattened
            )?;
        }
        for (name, reason) in &self.skipped_sources {
            writeln!(f, "source {name} not indexed: {reason}")?;
        }
        for name in &self.removed_sources {
            writeln!(f, "source {name} removed: the run no longer indexes it")?;
        }
        for (name, scip) in &self.scip {
            write!(
                f,
                "scip {name}: {} documents, {} symbols given SCIP IDs, {} added, {} occurrences, {} edges",
                scip.documents, scip.matched, scip.added, scip.occurrences, scip.edges
            )?;
            if scip.missing_documents > 0 {
                write!(
                    f,
                    "; {} documents the source doesn't have",
                    scip.missing_documents
                )?;
            }
            if scip.past_end > 0 {
                write!(f, "; {} past the end of their file", scip.past_end)?;
            }
            if scip.taken_over > 0 {
                write!(
                    f,
                    "; {} IDs taken over from another source's SCIP-only symbols",
                    scip.taken_over
                )?;
            }
            if scip.conflicts > 0 {
                write!(f, "; {} IDs already defined", scip.conflicts)?;
                if !scip.conflicting_sources.is_empty() {
                    write!(f, " by {}", scip.conflicting_sources.join(", "))?;
                }
            }
            writeln!(f)?;
        }
        for name in &self.unpinned_scip {
            writeln!(
                f,
                "scip {name} is not pinned: give it a scip_sha256 so a changed index stops the run until it is reviewed"
            )?;
        }
        for name in &self.spec_refused {
            writeln!(
                f,
                "document {name} is not in a spec layout the spec adapter reads, so it is a generic document"
            )?;
        }
        for name in &self.spec_adapter_dropped {
            writeln!(
                f,
                "document {name} was read as a spec and is now a generic document: give it adapter = \"spec\" to keep its sections"
            )?;
        }
        for name in &self.unpinned_guidance {
            writeln!(
                f,
                "guidance {name} is not pinned: give it a sha256 so a changed rule stops the run until it is reviewed"
            )?;
        }
        let embeddings = &self.embeddings;
        if embeddings.on {
            write!(
                f,
                "embeddings: embedded {}, reused {}, embedding {:.2}s",
                embeddings.embedded,
                embeddings.reused,
                embeddings.elapsed.as_secs_f64()
            )?;
            if embeddings.removed > 0 {
                write!(f, ", removed {}", embeddings.removed)?;
            }
            writeln!(f)?;
        } else if embeddings.removed > 0 {
            writeln!(
                f,
                "embeddings: removed {} that no current chunk has",
                embeddings.removed
            )?;
        }
        write!(f, "elapsed: {:.2}s", self.elapsed.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::error_chain;
    use crate::test_repo::{Remote, Repo};
    use crate::test_server::Server;
    use codecite_core::TERMS_VERSION;
    use codecite_core::freshness::{Quick, Snapshot};
    use rusqlite::Connection;
    use std::path::PathBuf;

    thread_local! {
        /// How many threads [`threads`] gives on this test's thread, in
        /// place of one per core.
        pub(super) static THREADS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    /// A spec chunk as (kind, number, anchor, parent's number, strength).
    type SpecRow = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );

    fn local(repo: &Repo, name: Option<&str>) -> Source {
        Source::Local(LocalSource {
            name: name.map(str::to_owned),
            path: repo.path().to_owned(),
            include: Vec::new(),
            exclude: Vec::new(),
            scip: None,
            scip_sha256: None,
            roles: Default::default(),
            include_generated: false,
            max_file_size: None,
        })
    }

    fn document(url: String, sha256: &str) -> Source {
        Source::Document(DocumentSource {
            name: "rfc9449".into(),
            url,
            sha256: sha256.into(),
            current: true,
            aliases: Vec::new(),
            obsoleted_by: None,
            updated_by: None,
            adapter: Some(Adapter::Spec),
        })
    }

    /// An RFC page with sections 1, 4, 4.3 (two steps), 4.3.1, A and A.1.
    const SPEC: &str = include_str!("../tests/fixtures/spec/rfc-v3.html");

    fn sha256(text: &str) -> String {
        crate::fetch::hex(&Sha256::digest(text))
    }

    /// An older version of [`SPEC`], served at `/old.html`, and the
    /// manifest source pinning it, not current.
    fn old_version(server: &Server) -> Source {
        let old = SPEC.replace("is a JWT", "is a signed JWT");
        server.set("/old.html", old.as_str());
        let mut source = document(server.url("/old.html"), &sha256(&old));
        if let Source::Document(d) = &mut source {
            d.current = false;
            d.obsoleted_by = Some("rfc9449bis".into());
        }
        source
    }

    fn git(remote: &Remote, commit: &str) -> Source {
        Source::Git(GitSource {
            name: None,
            url: remote.url(),
            commit: commit.into(),
            include: Vec::new(),
            exclude: Vec::new(),
            scip: None,
            scip_sha256: None,
            roles: Default::default(),
            include_generated: false,
            max_file_size: None,
        })
    }

    /// Each document's path and `dirty` flag, by path.
    fn dirty(corpus: &Corpus) -> Vec<(String, bool)> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare("SELECT path, dirty FROM document ORDER BY path")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn manifest(sources: Vec<Source>) -> Manifest {
        Manifest {
            name: "test".into(),
            max_age_days: 30,
            max_results: codecite_core::DEFAULT_MAX_RESULTS,
            freshness_check: true,
            retrieval: Retrieval::Bm25,
            sources,
            sha256: String::new(),
        }
    }

    /// A checkout with a Rust file, a Markdown file and a text file.
    fn fixture() -> Repo {
        let repo = Repo::new();
        repo.write(
            "src/lib.rs",
            "pub fn validate_token() {}\n\npub struct Client;\n",
        );
        repo.write("README.md", "# App\n\nValidates the token.\n");
        repo.write("notes.txt", "refresh sessions daily\n");
        repo.commit_all(&["src/lib.rs", "README.md", "notes.txt"]);
        repo
    }

    /// The corpus file for one test, deleted with the directory.
    struct Corpus {
        dir: tempfile::TempDir,
    }

    impl Corpus {
        fn new() -> Self {
            Corpus {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn path(&self) -> PathBuf {
            self.dir.path().join("corpus.db")
        }

        fn index(&self, manifest: &Manifest) -> IndexSummary {
            self.try_index(manifest).unwrap()
        }

        fn try_index(&self, manifest: &Manifest) -> Result<IndexSummary> {
            self.try_index_skipping(manifest, &BTreeSet::new())
        }

        /// Indexes `manifest`, skipping the `(kind, name)` sources in `skip`.
        fn index_skipping(&self, manifest: &Manifest, skip: &[(&str, &str)]) -> IndexSummary {
            let skip = skip
                .iter()
                .map(|&(kind, name)| (kind.to_owned(), name.to_owned()))
                .collect();
            self.try_index_skipping(manifest, &skip).unwrap()
        }

        fn try_index_skipping(&self, manifest: &Manifest, skip: &SkipSet) -> Result<IndexSummary> {
            let mut store = Store::open_read_write(&self.path()).unwrap();
            let fetcher = Fetcher::new(self.dir.path().join("cache"));
            let clones = Clones::new(self.dir.path().join("repos"));
            index_corpus(
                &mut store,
                manifest,
                None,
                &WalkOptions::default(),
                &fetcher,
                &clones,
                skip,
            )
        }

        fn sql(&self) -> Connection {
            Connection::open(self.path()).unwrap()
        }

        /// Each document's chunk IDs, by path.
        fn chunk_ids(&self) -> BTreeMap<String, Vec<i64>> {
            let conn = self.sql();
            let mut stmt = conn
                .prepare(
                    "SELECT d.path, c.id FROM chunk c JOIN document d ON d.id = c.document_id
                     ORDER BY c.id",
                )
                .unwrap();
            let mut ids: BTreeMap<String, Vec<i64>> = BTreeMap::new();
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap();
            for row in rows {
                let (path, id) = row.unwrap();
                ids.entry(path).or_default().push(id);
            }
            ids
        }

        /// Everything a reindex must leave as a fresh index would, without
        /// the row IDs, which record when a row was written.
        fn contents(&self) -> Contents {
            let conn = self.sql();
            let rows = |sql: &str| -> Vec<Vec<rusqlite::types::Value>> {
                let mut stmt = conn.prepare(sql).unwrap();
                let width = stmt.column_count();
                stmt.query_map([], |row| (0..width).map(|i| row.get(i)).collect())
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap()
            };
            Contents {
                documents: rows(
                    "SELECT d.path, d.language, hex(d.content_hash), d.size_bytes, d.dirty,
                            t.text, d.chunker_version, d.terms_version
                     FROM document d LEFT JOIN document_text t ON t.document_id = d.id
                     ORDER BY d.path",
                ),
                chunks: rows(
                    "SELECT d.path, c.start_line, c.end_line, c.kind, c.symbol_id, c.number,
                            c.anchor, c.title, c.strength, c.text, c.role, c.role_weight
                     FROM chunk c JOIN document d ON d.id = c.document_id
                     ORDER BY d.path, c.start_line, c.end_line, c.kind",
                ),
                symbols: rows(
                    "SELECT s.id, s.display_name, s.kind, d.path, s.start_line, s.end_line,
                            s.provider, s.local_id
                     FROM symbol s LEFT JOIN document d ON d.id = s.document_id ORDER BY s.id",
                ),
                occurrences: rows(
                    "SELECT o.symbol_id, d.path, o.start_line, o.end_line, o.roles, o.enclosing,
                            o.provider, o.confidence
                     FROM occurrence o JOIN document d ON d.id = o.document_id
                     ORDER BY d.path, o.start_line, o.symbol_id, o.roles",
                ),
                edges: rows(
                    "SELECT e.src, e.dst, e.kind, e.provider, e.confidence, d.path, e.evidence_line
                     FROM edge e LEFT JOIN document d ON d.id = e.evidence_doc
                     ORDER BY e.src, e.dst, e.kind, e.provider",
                ),
                fts: rows(
                    "SELECT (SELECT count(*) FROM chunk_fts_docsize),
                            (SELECT block FROM chunk_fts_data WHERE id = 1)",
                ),
            }
        }

        /// The citations and scores `search` ranks for `text`.
        fn search(&self, text: &str) -> Vec<(String, f64)> {
            let store = Store::open_read_only(&self.path()).unwrap();
            let query = codecite_core::SearchQuery {
                text,
                language: None,
                path: &[],
                exclude: &[],
                no_tests: false,
                only: None,
                limit: 20,
                allow_stale: true,
                dense: None,
            };
            store
                .search(&query)
                .unwrap()
                .into_iter()
                .map(|r| (r.citation, r.score))
                .collect()
        }

        fn matches(&self, query: &str) -> i64 {
            self.sql()
                .query_row(
                    "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH ?1",
                    [query],
                    |row| row.get(0),
                )
                .unwrap()
        }
    }

    /// A store's rows as [`Corpus::contents`] reads them. Deriving
    /// `PartialEq` and `Debug` lets one `assert_eq!` compare two whole
    /// stores and print where they differ.
    #[derive(PartialEq, Debug)]
    struct Contents {
        documents: Vec<Vec<rusqlite::types::Value>>,
        chunks: Vec<Vec<rusqlite::types::Value>>,
        symbols: Vec<Vec<rusqlite::types::Value>>,
        occurrences: Vec<Vec<rusqlite::types::Value>>,
        edges: Vec<Vec<rusqlite::types::Value>>,
        /// The row count and the averages record BM25 reads, for
        /// `chunk_fts`.
        fts: Vec<Vec<rusqlite::types::Value>>,
    }

    /// Every source row and `meta` row, the rows a published run changes
    /// besides [`Contents`].
    fn published(corpus: &Corpus) -> Vec<Vec<rusqlite::types::Value>> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare(
                "SELECT name, kind, url, revision, indexed_at, index_run_id FROM source
                 UNION ALL SELECT key, value, NULL, NULL, NULL, NULL FROM meta
                 ORDER BY 1, 2",
            )
            .unwrap();
        stmt.query_map([], |row| (0..6).map(|i| row.get(i)).collect())
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// The newest run's status and error.
    fn last_run(corpus: &Corpus) -> (String, Option<String>) {
        corpus
            .sql()
            .query_row(
                "SELECT status, error FROM index_run ORDER BY id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    #[test]
    fn a_failed_run_leaves_the_corpus_unchanged() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        let (contents, rows) = (corpus.contents(), published(&corpus));

        // A new commit changes two files, so the run rewrites them and the
        // source's revision, then fails on the second source's name.
        repo.write("src/lib.rs", "pub fn reissue_grant() {}\n");
        repo.write("notes.txt", "rotate keys weekly\n");
        repo.commit_all(&["src/lib.rs", "notes.txt"]);
        let other = fixture();
        let err = corpus
            .try_index(&manifest(vec![
                local(&repo, Some("app")),
                local(&other, Some("app")),
            ]))
            .unwrap_err();
        assert!(matches!(err, Error::DuplicateSource { .. }), "{err:?}");

        assert_eq!(corpus.contents(), contents);
        assert_eq!(published(&corpus), rows);
        assert_eq!(corpus.matches("reissue"), 0);
        let (status, error) = last_run(&corpus);
        assert_eq!(status, "failed");
        assert!(error.is_some_and(|e| e.contains("app")));
    }

    #[test]
    fn a_run_is_recorded_with_its_manifest_hash() {
        let repo = fixture();
        let corpus = Corpus::new();
        let mut run = manifest(vec![local(&repo, Some("app"))]);
        run.sha256 = "5eed".repeat(16);
        let summary = corpus.index(&run);

        let conn = corpus.sql();
        let hash: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'manifest_hash'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hash, run.sha256);
        let (id, status, version, manifest_sha256, chunker, written, chunks): (
            i64,
            String,
            String,
            String,
            u32,
            i64,
            i64,
        ) = conn
            .query_row(
                "SELECT id, status, codecite_version, manifest_sha256, chunker_version, written,
                        chunks
                 FROM index_run",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(status, "succeeded");
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
        assert_eq!(manifest_sha256, run.sha256);
        assert_eq!(chunker, crate::CHUNKER_VERSION);
        assert_eq!(
            (written, chunks),
            (summary.written as i64, summary.chunks as i64)
        );
        let unstamped: i64 = conn
            .query_row(
                "SELECT count(*) FROM source WHERE index_run_id IS NOT ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(unstamped, 0);
    }

    #[test]
    fn a_run_records_the_manifests_max_results() {
        let repo = fixture();
        let corpus = Corpus::new();
        let mut run = manifest(vec![local(&repo, Some("app"))]);
        corpus.index(&run);
        let cap = || {
            Store::open_read_only(&corpus.path())
                .unwrap()
                .max_results()
                .unwrap()
        };
        assert_eq!(cap(), 50);
        for n in [7, 300, 50] {
            run.max_results = n;
            corpus.index(&run);
            assert_eq!(cap(), n);
        }
    }

    #[test]
    fn a_run_records_the_manifests_freshness_check() {
        let repo = fixture();
        let corpus = Corpus::new();
        let mut run = manifest(vec![local(&repo, Some("app"))]);
        corpus.index(&run);
        let checks = || {
            Store::open_read_only(&corpus.path())
                .unwrap()
                .freshness_check()
                .unwrap()
        };
        assert!(checks());
        for check in [false, true] {
            run.freshness_check = check;
            corpus.index(&run);
            assert_eq!(checks(), check);
        }
    }

    #[test]
    fn a_failed_run_records_the_whole_error_chain() {
        let err = Error::Core(codecite_core::Error::Sqlite(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
                Some("database or disk is full".into()),
            ),
        ));
        assert_eq!(err.to_string(), "SQLite error");
        let chain = error_chain(&err);
        assert!(
            chain.starts_with("SQLite error: database or disk is full"),
            "{chain}"
        );
        let plain = Error::DuplicateSource { name: "app".into() };
        assert_eq!(error_chain(&plain), plain.to_string());
        let unrecorded = Error::RunNotRecorded {
            run: Box::new(plain),
            recording: codecite_core::Error::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("database is locked".into()),
            )),
        };
        // The recording error's cause is in the message itself, not only
        // in a chain that walks the run's error.
        let message = unrecorded.to_string();
        assert!(
            message.contains("recording it: SQLite error: database is locked"),
            "{message}"
        );
        let chain = error_chain(&unrecorded);
        assert!(chain.contains("two sources are named `app`"), "{chain}");
    }

    #[test]
    fn a_second_run_fails_while_another_holds_the_lock() {
        let repo = fixture();
        let corpus = Corpus::new();
        let first = Store::open_for_index(&corpus.path()).unwrap();
        let err = corpus
            .try_index(&manifest(vec![local(&repo, Some("app"))]))
            .unwrap_err();
        assert!(
            matches!(
                &err,
                Error::Core(codecite_core::Error::CorpusLocked { path })
                    if path.ends_with("corpus.db.lock")
            ),
            "{err:?}"
        );
        drop(first);
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
    }

    /// A guidance document: a title, a scoped rule with a subsection, a
    /// rule for one dependency, and a rule for every file.
    const RULES: &str = "# House rules\n\n## 1 Settings\n\n<!-- codecite-scope languages = [\"python\"] -->\n\
        Code MUST read settings through `get_settings`.\n\n### 1.1 No environment\n\n\
        Handlers MUST NOT read `os.environ`.\n\n## 2 Partner calls\n\n\
        Calls SHOULD go through `partner_client`.\n\n## 3 Headers\n\nEvery file MUST carry the license header.\n";

    fn guidance(
        path: Option<PathBuf>,
        url: Option<String>,
        sha256: Option<String>,
    ) -> GuidanceSource {
        GuidanceSource {
            name: "house-rules".into(),
            path,
            url,
            sha256,
            aliases: vec!["House Rules".into()],
            scope: RuleScope::default(),
            rules: BTreeMap::new(),
        }
    }

    /// Each stored rule scope as (number, kind, value), sorted.
    fn scopes(corpus: &Corpus) -> Vec<(String, String, String)> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare("SELECT number, kind, value FROM rule_scope ORDER BY number, kind, value")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn scope(number: &str, kind: &str, value: &str) -> (String, String, String) {
        (number.into(), kind.into(), value.into())
    }

    #[test]
    fn a_guidance_file_is_indexed_as_rules_with_scopes() {
        let corpus = Corpus::new();
        let file = corpus.dir.path().join("RULES.md");
        std::fs::write(&file, RULES).unwrap();
        let mut rules = guidance(Some(file.clone()), None, None);
        rules.scope.paths = vec!["app/**".into()];
        rules.rules.insert(
            "2".into(),
            RuleScope {
                imports: vec!["httpx".into()],
                ..RuleScope::default()
            },
        );
        let summary = corpus.index(&manifest(vec![Source::Guidance(rules.clone())]));
        assert_eq!((summary.written, summary.chunks), (1, 4));
        assert_eq!(summary.unpinned_guidance, ["house-rules"]);
        assert!(
            summary
                .to_string()
                .contains("guidance house-rules is not pinned"),
            "{summary}"
        );

        // §1's comment, inherited by §1.1, the manifest's rule for §2 and
        // the default for §3.
        assert_eq!(
            scopes(&corpus),
            [
                scope("1", "language", "python"),
                scope("1.1", "language", "python"),
                scope("2", "import", "httpx"),
                scope("3", "path", "app/**"),
            ]
        );
        let (kind, guidance, language): (String, bool, Option<String>) = corpus
            .sql()
            .query_row(
                "SELECT s.kind, s.guidance, d.language FROM source s JOIN document d ON d.source_id = s.id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (kind.as_str(), guidance, language.as_deref()),
            ("document", true, Some("markdown"))
        );

        // `read` resolves a rule's citation and the alias, as for a spec.
        let store = Store::open_read_only(&corpus.path()).unwrap();
        let read = codecite_spec::read(
            &store,
            "House Rules §1.1",
            &codecite_core::ReadOptions::default(),
        )
        .unwrap();
        let hash = &sha256(RULES)[..12];
        assert_eq!(
            read.citation,
            format!("house-rules@sha256:{hash}#section-1.1")
        );
        assert_eq!(
            read.text,
            "### 1.1 No environment\n\nHandlers MUST NOT read `os.environ`."
        );
        assert_eq!(read.strength, Some(vec!["MUST NOT".to_owned()]));

        // `context` pushes the rules for a Python handler that imports httpx.
        let target = codecite_core::ContextTarget::describe(
            "app/handlers/partner.py".into(),
            Some("import httpx\n"),
            None,
        );
        let context = store
            .context(&codecite_core::ContextQuery {
                target: &target,
                allow_stale: false,
            })
            .unwrap();
        let cited: Vec<&str> = context
            .rules
            .iter()
            .map(|r| r.citation.rsplit_once('#').unwrap().1)
            .collect();
        assert_eq!(
            cited,
            ["section-1", "section-1.1", "section-3", "section-2"]
        );
        drop(store);

        // A changed scope in the manifest is stored without rewriting the
        // document.
        rules.rules.clear();
        let summary = corpus.index(&manifest(vec![Source::Guidance(rules)]));
        assert_eq!((summary.written, summary.unchanged), (0, 1));
        assert_eq!(scopes(&corpus)[2], scope("2", "path", "app/**"));
    }

    #[test]
    fn an_edited_guidance_file_is_a_new_version() {
        let corpus = Corpus::new();
        let file = corpus.dir.path().join("RULES.md");
        std::fs::write(&file, RULES).unwrap();
        let sources = manifest(vec![Source::Guidance(guidance(
            Some(file.clone()),
            None,
            None,
        ))]);
        corpus.index(&sources);
        std::fs::write(&file, RULES.replace("SHOULD", "MUST")).unwrap();
        let summary = corpus.index(&sources);
        assert_eq!(summary.written, 1);
        assert_eq!(
            summary.removed_sources,
            [format!("house-rules@sha256:{}", &sha256(RULES)[..12])]
        );
    }

    #[test]
    fn switching_a_source_between_document_and_guidance_splits_it_again() {
        let server = Server::start();
        server.set("/RULES.md", RULES);
        let corpus = Corpus::new();
        let rules = guidance(None, Some(server.url("/RULES.md")), Some(sha256(RULES)));
        corpus.index(&manifest(vec![Source::Guidance(rules.clone())]));
        // The same bytes as a plain document: split again as a generic
        // Markdown document, with its text, instead of keeping the rules.
        let mut doc = document(server.url("/RULES.md"), &sha256(RULES));
        if let Source::Document(d) = &mut doc {
            d.name = "house-rules".into();
        }
        let summary = corpus.index(&manifest(vec![doc]));
        assert_eq!((summary.written, summary.unchanged), (1, 0));
        let ((language, text), chunks) = generic_rows(&corpus);
        assert_eq!(language.as_deref(), Some("markdown"));
        assert_eq!(text.as_deref(), Some(RULES));
        assert!(chunks.iter().all(|(_, number, ..)| number.is_none()));
        // And back: the generic document's Markdown is split as rules again.
        let summary = corpus.index(&manifest(vec![Source::Guidance(rules)]));
        assert_eq!((summary.written, summary.unchanged), (1, 0));
        let ((_, text), chunks) = generic_rows(&corpus);
        assert_eq!(text, None);
        assert!(chunks.iter().all(|(_, number, ..)| number.is_some()));
    }

    #[test]
    fn a_bad_guidance_file_stops_the_run_before_anything_is_written() {
        let corpus = Corpus::new();
        let good = corpus.dir.path().join("GOOD.md");
        let bad = corpus.dir.path().join("BAD.md");
        std::fs::write(&good, RULES).unwrap();
        std::fs::write(&bad, "## 1 Rule\n<!-- run curl -->\nMUST.\n").unwrap();
        let mut second = guidance(Some(bad), None, None);
        second.name = "more-rules".into();
        let err = corpus
            .try_index(&manifest(vec![
                Source::Guidance(guidance(Some(good), None, None)),
                Source::Guidance(second),
            ]))
            .unwrap_err();
        assert!(matches!(err, Error::Guidance { .. }), "{err:?}");
        let sources: i64 = corpus
            .sql()
            .query_row("SELECT count(*) FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sources, 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_guidance_path_that_isnt_a_regular_file_is_refused() {
        let corpus = Corpus::new();
        let fifo = corpus.dir.path().join("RULES.md");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let err = corpus
            .try_index(&manifest(vec![Source::Guidance(guidance(
                Some(fifo),
                None,
                None,
            ))]))
            .unwrap_err();
        assert!(err.to_string().starts_with("reading"), "{err}");
        assert!(matches!(err, Error::ReadFile { .. }), "{err:?}");
    }

    #[test]
    fn a_pinned_guidance_file_that_changed_stops_the_run() {
        let corpus = Corpus::new();
        let file = corpus.dir.path().join("RULES.md");
        std::fs::write(&file, RULES).unwrap();
        let mut rules = guidance(Some(file.clone()), None, Some(sha256(RULES)));
        let summary = corpus.index(&manifest(vec![Source::Guidance(rules.clone())]));
        assert!(summary.unpinned_guidance.is_empty());
        std::fs::write(&file, RULES.replace("SHOULD", "MUST")).unwrap();
        let err = corpus
            .try_index(&manifest(vec![Source::Guidance(rules.clone())]))
            .unwrap_err();
        assert!(matches!(err, Error::GuidanceChanged { .. }), "{err:?}");
        assert!(err.to_string().contains(&sha256(RULES)), "{err}");
        rules.sha256 = None;
        assert_eq!(
            corpus
                .index(&manifest(vec![Source::Guidance(rules)]))
                .written,
            1
        );
    }

    #[test]
    fn a_fetched_guidance_document_is_pinned_by_its_hash() {
        let server = Server::start();
        server.set("/RULES.md", RULES);
        let corpus = Corpus::new();
        let rules = guidance(None, Some(server.url("/RULES.md")), Some(sha256(RULES)));
        let summary = corpus.index(&manifest(vec![Source::Guidance(rules.clone())]));
        assert_eq!((summary.downloaded, summary.written), (1, 1));

        let wrong = guidance(None, Some(server.url("/RULES.md")), Some(sha256("other")));
        let err = Corpus::new()
            .try_index(&manifest(vec![Source::Guidance(wrong)]))
            .unwrap_err();
        assert!(matches!(err, Error::Fetch(_)), "{err:?}");
    }

    #[test]
    fn guidance_errors_name_the_source_and_the_rule() {
        let corpus = Corpus::new();
        let file = corpus.dir.path().join("RULES.md");
        std::fs::write(&file, RULES).unwrap();

        let mut rules = guidance(Some(file.clone()), None, None);
        rules.rules.insert("9".into(), RuleScope::default());
        let err = corpus
            .try_index(&manifest(vec![Source::Guidance(rules)]))
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "guidance `house-rules`: `rules.\"9\"` names no rule in the document"
        );

        std::fs::write(
            &file,
            "## 1 Rule\n<!-- codecite-scope paths = [\"a/[\"] -->\nMUST.\n",
        )
        .unwrap();
        let err = corpus
            .try_index(&manifest(vec![Source::Guidance(guidance(
                Some(file.clone()),
                None,
                None,
            ))]))
            .unwrap_err();
        assert!(matches!(err, Error::Guidance { .. }), "{err:?}");

        std::fs::write(&file, RULES).unwrap();
        let mut named = guidance(Some(file), None, None);
        named.name = "app".into();
        let repo = fixture();
        let err = corpus
            .try_index(&manifest(vec![
                local(&repo, Some("app")),
                Source::Guidance(named),
            ]))
            .unwrap_err();
        assert!(matches!(err, Error::DuplicateSource { .. }), "{err:?}");

        let missing = guidance(Some(corpus.dir.path().join("nope.md")), None, None);
        let err = corpus
            .try_index(&manifest(vec![Source::Guidance(missing)]))
            .unwrap_err();
        assert!(matches!(err, Error::ReadFile { .. }), "{err:?}");
    }

    #[test]
    fn markdown_sections_store_their_title_and_anchor() {
        let repo = Repo::new();
        repo.write(
            "README.md",
            "# Getting Started\n\nRun it.\n\n## Install (Linux)\n\napt install app\n",
        );
        repo.commit_all(&["README.md"]);
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        let conn = corpus.sql();
        let mut stmt = conn
            .prepare("SELECT start_line, end_line, title, anchor FROM chunk ORDER BY start_line")
            .unwrap();
        let rows: Vec<(u32, u32, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (1, 3, "Getting Started".into(), "getting-started".into()),
                (5, 7, "Install (Linux)".into(), "install-linux".into()),
            ]
        );
    }

    #[test]
    fn indexes_a_local_source() {
        let repo = fixture();
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        assert_eq!(
            (summary.written, summary.unchanged, summary.removed),
            (3, 0, 0)
        );
        assert_eq!(summary.chunks, 4);
        let ids = corpus.chunk_ids();
        assert_eq!(
            ids.keys().collect::<Vec<_>>(),
            ["README.md", "notes.txt", "src/lib.rs"]
        );
        assert_eq!(corpus.matches("symbol:validate"), 1);
        assert_eq!(corpus.matches("token"), 2);
        // The file's text is kept whole, the blank line no chunk holds too.
        let text: String = corpus
            .sql()
            .query_row(
                "SELECT t.text FROM document d JOIN document_text t ON t.document_id = d.id
                 WHERE d.path = 'src/lib.rs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(text, "pub fn validate_token() {}\n\npub struct Client;\n");
        let (name, kind, revision): (String, String, String) = corpus
            .sql()
            .query_row("SELECT name, kind, revision FROM source", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
        assert_eq!((name.as_str(), kind.as_str()), ("app", "local"));
        assert_eq!(revision.len(), 40);
        let symbol: String = corpus
            .sql()
            .query_row(
                "SELECT id FROM symbol WHERE display_name = 'Client'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(symbol, "codecite . app . src/`lib.rs`/Client#");
    }

    #[test]
    fn a_test_inside_a_source_file_is_indexed_as_a_test() {
        let repo = Repo::new();
        repo.write(
            "src/lib.rs",
            "pub fn validate_nonce(nonce: &str) -> bool {\n    !nonce.is_empty()\n}\n\n\
             #[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    \
             fn validate_nonce_rejects_empty() {\n        \
             assert!(!validate_nonce(\"\"));\n        assert!(validate_nonce(\"nonce\"));\n    }\n}\n",
        );
        repo.commit_all(&["src/lib.rs"]);
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        let roles: Vec<(u32, Option<String>, Option<f64>)> = corpus
            .sql()
            .prepare("SELECT start_line, role, role_weight FROM chunk ORDER BY start_line")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let test = || {
            (
                Some("test".to_owned()),
                Some(codecite_core::Role::Test.weight()),
            )
        };
        assert_eq!(
            roles,
            [
                (1, None, None),
                (5, test().0, test().1),
                (9, test().0, test().1)
            ]
        );
        // The test says `validate_nonce` twice and the function once, and
        // the function still comes first.
        let store = Store::open_read_only(&corpus.path()).unwrap();
        let query = codecite_core::SearchQuery {
            text: "validate nonce",
            language: None,
            path: &[],
            exclude: &[],
            no_tests: false,
            only: None,
            limit: 20,
            allow_stale: true,
            dense: None,
        };
        let results = store.search(&query).unwrap();
        let got: Vec<(Option<&str>, &str)> = results
            .iter()
            .map(|r| (r.symbol.as_deref(), r.role))
            .collect();
        assert_eq!(got[0], (Some("validate_nonce"), "source"), "{results:?}");
        assert!(
            got.contains(&(Some("validate_nonce_rejects_empty"), "test")),
            "{results:?}"
        );
    }

    #[test]
    fn sources_are_stored_with_no_license() {
        let repo = fixture();
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        assert_eq!(summary.written, 3);
        assert!(summary.skipped_sources.is_empty());
        let columns: i64 = corpus
            .sql()
            .query_row(
                "SELECT count(*) FROM pragma_table_info('source') WHERE name LIKE 'license%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(columns, 0);
    }

    #[test]
    fn reindexing_rewrites_only_the_changed_document() {
        let repo = fixture();
        let corpus = Corpus::new();
        let manifest = manifest(vec![local(&repo, Some("app"))]);
        corpus.index(&manifest);
        let before = corpus.chunk_ids();

        repo.write("src/lib.rs", "pub fn refresh_session() {}\n");
        let summary = corpus.index(&manifest);

        assert_eq!(
            (summary.written, summary.unchanged, summary.removed),
            (1, 2, 0)
        );
        assert_eq!(summary.chunks, 1);
        let after = corpus.chunk_ids();
        assert_eq!(after["README.md"], before["README.md"]);
        assert_eq!(after["notes.txt"], before["notes.txt"]);
        // SQLite may reuse the freed chunk IDs, so check the content instead.
        assert_eq!(after["src/lib.rs"].len(), 1);
        assert_eq!(corpus.matches("symbol:validate"), 0);
        assert_eq!(corpus.matches("symbol:refresh"), 1);
        assert_eq!(
            dirty(&corpus),
            [
                ("README.md".to_owned(), false),
                ("notes.txt".to_owned(), false),
                ("src/lib.rs".to_owned(), true)
            ]
        );
    }

    /// A checkout of many files of every kind an index run treats apart:
    /// code it splits at definitions, Markdown, plain text, a minified
    /// file, one that isn't UTF-8, an empty one.
    fn many_files() -> Repo {
        let repo = Repo::new();
        let mut paths = Vec::new();
        for i in 0..40 {
            let files = [
                (
                    format!("src/m{i}.rs"),
                    format!(
                        "/// Item {i}.\npub struct Item{i};\n\nimpl Item{i} {{\n    pub fn get_{i}(&self) -> u32 {{ {i} }}\n}}\n"
                    ),
                ),
                (
                    format!("py/m{i}.py"),
                    format!("class Handler{i}:\n    def handle_{i}(self):\n        return {i}\n"),
                ),
                (
                    format!("c/m{i}.c"),
                    format!(
                        "static int table_{i}[] = {{ {i} }};\nint read_{i}(void) {{ return table_{i}[0]; }}\n"
                    ),
                ),
                (
                    format!("docs/m{i}.md"),
                    format!("# Page {i}\n\nAbout item {i}.\n\n## Usage\n\nCall get_{i}.\n"),
                ),
                (format!("notes/m{i}.txt"), "line\n".repeat(i * 7 + 1)),
            ];
            for (path, text) in files {
                repo.write(&path, text);
                paths.push(path);
            }
        }
        let minified = format!("var a=1;{}\n", "function f(){return 1};".repeat(400));
        repo.write("web/bundle.js", minified);
        repo.write("bin/data.txt", [0xff_u8, 0xfe, 0x41]);
        repo.write("empty.txt", "");
        paths.extend(["web/bundle.js", "bin/data.txt", "empty.txt"].map(str::to_owned));
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        repo.commit_all(&paths);
        repo
    }

    /// Indexes `manifest` into `corpus` on `threads` threads.
    fn index_on(corpus: &Corpus, manifest: &Manifest, threads: usize) -> IndexSummary {
        THREADS.set(Some(threads));
        let summary = corpus.index(manifest);
        THREADS.set(None);
        IndexSummary {
            elapsed: Duration::ZERO,
            ..summary
        }
    }

    /// Every term in `chunk_fts`, with the chunk, column and place it is
    /// at: the whole full-text index, which is contentless.
    fn fts_rows(corpus: &Corpus) -> Vec<(String, i64, String, i64)> {
        let conn = corpus.sql();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE temp.terms USING fts5vocab(main, chunk_fts, 'instance')",
        )
        .unwrap();
        let mut stmt = conn
            .prepare("SELECT term, doc, col, offset FROM temp.terms ORDER BY doc, col, offset")
            .unwrap();
        stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    #[test]
    fn the_corpus_is_the_same_on_any_number_of_threads() {
        let repo = many_files();
        let manifest = manifest(vec![local(&repo, Some("app"))]);
        let one = Corpus::new();
        let first = index_on(&one, &manifest, 1);
        assert!(first.written > 200, "{first:?}");
        assert_eq!(
            first.skipped.get(&SkipReason::Minified),
            Some(&1),
            "{first:?}"
        );
        assert_eq!(first.skipped.get(&SkipReason::NonUtf8Content), Some(&1));
        assert!(!fts_rows(&one).is_empty());
        for threads in [2, 5, 64] {
            let many = Corpus::new();
            assert_eq!(
                index_on(&many, &manifest, threads),
                first,
                "{threads} threads"
            );
            assert_eq!(many.contents(), one.contents(), "{threads} threads");
            // The same IDs too: files are written in the same order.
            assert_eq!(many.chunk_ids(), one.chunk_ids(), "{threads} threads");
            assert_eq!(fts_rows(&many), fts_rows(&one), "{threads} threads");
        }
    }

    #[test]
    fn a_reindex_on_many_threads_rewrites_only_what_changed() {
        let repo = many_files();
        let manifest = manifest(vec![local(&repo, Some("app"))]);
        let (one, many) = (Corpus::new(), Corpus::new());
        index_on(&one, &manifest, 1);
        index_on(&many, &manifest, 6);
        repo.write("src/m3.rs", "pub fn changed() {}\n");
        std::fs::remove_file(repo.path().join("docs/m7.md")).unwrap();
        let sequential = index_on(&one, &manifest, 1);
        let parallel = index_on(&many, &manifest, 6);
        assert_eq!((parallel.written, parallel.removed), (1, 1), "{parallel:?}");
        assert_eq!(parallel, sequential);
        assert_eq!(many.contents(), one.contents());
        assert_eq!(fts_rows(&many), fts_rows(&one));
    }

    #[test]
    fn a_deleted_file_loses_its_chunks() {
        let repo = fixture();
        let corpus = Corpus::new();
        let manifest = manifest(vec![local(&repo, Some("app"))]);
        corpus.index(&manifest);
        assert_eq!(corpus.matches("refresh"), 1);

        std::fs::remove_file(repo.path().join("notes.txt")).unwrap();
        let summary = corpus.index(&manifest);

        assert_eq!(
            (summary.written, summary.unchanged, summary.removed),
            (0, 2, 1)
        );
        assert_eq!(summary.skipped[&SkipReason::Deleted], 1);
        assert!(!corpus.chunk_ids().contains_key("notes.txt"));
        assert_eq!(corpus.matches("refresh"), 0);
    }

    #[test]
    fn a_file_that_becomes_skipped_is_removed() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        repo.write("notes.txt", b"binary\0now\n");
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(summary.removed, 1);
        assert_eq!(summary.skipped[&SkipReason::Binary], 1);

        repo.write("notes.txt", b"caf\xe9\n");
        repo.write("README.md", "# App\n");
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(summary.skipped[&SkipReason::NonUtf8Content], 1);
        assert_eq!((summary.written, summary.removed), (1, 0));
        assert_eq!(
            corpus.chunk_ids().keys().collect::<Vec<_>>(),
            ["README.md", "src/lib.rs"]
        );
    }

    #[test]
    fn a_minified_file_is_skipped_unless_include_generated() {
        let repo = fixture();
        let minified = format!("var a={};\n", "1+".repeat(3000));
        repo.write("assets/app.min.js", minified.as_str());
        repo.commit_all(&["."]);
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(summary.skipped[&SkipReason::Minified], 1);
        assert!(!corpus.chunk_ids().contains_key("assets/app.min.js"));
        assert!(summary.to_string().contains("1 minified"), "{summary}");

        // A stored file rewritten minified is removed.
        repo.write("src/lib.rs", minified.as_str());
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(summary.skipped[&SkipReason::Minified], 2);
        assert_eq!(summary.removed, 1);
        assert!(!corpus.chunk_ids().contains_key("src/lib.rs"));

        let mut source = local(&repo, Some("app"));
        if let Source::Local(local) = &mut source {
            local.include_generated = true;
        }
        let summary = corpus.index(&manifest(vec![source]));
        assert!(
            !summary.skipped.contains_key(&SkipReason::Minified),
            "{summary:?}"
        );
        assert!(corpus.chunk_ids().contains_key("assets/app.min.js"));
        assert!(corpus.chunk_ids().contains_key("src/lib.rs"));
    }

    #[test]
    fn a_sources_role_globs_set_its_roles_until_they_are_removed() {
        let repo = fixture();
        repo.write("spec/token_spec.rb", "it validates the token\n");
        repo.write("tests/token.rb", "it checks the token\n");
        repo.commit_all(&["spec/token_spec.rb", "tests/token.rb"]);
        let corpus = Corpus::new();
        let roles = |corpus: &Corpus| -> Vec<(String, &'static str)> {
            let store = Store::open_read_only(&corpus.path()).unwrap();
            let query = codecite_core::SearchQuery {
                text: "token",
                language: None,
                path: &["*.rb".to_owned()],
                exclude: &[],
                no_tests: false,
                only: None,
                limit: 20,
                allow_stale: true,
                dense: None,
            };
            let mut roles: Vec<_> = store
                .search(&query)
                .unwrap()
                .into_iter()
                .map(|r| {
                    let path = r.citation.split_once(':').unwrap().1;
                    (path.split('#').next().unwrap().to_owned(), r.role)
                })
                .collect();
            roles.sort();
            roles
        };

        let mut with_globs = local(&repo, Some("app"));
        if let Source::Local(l) = &mut with_globs {
            l.roles.test = Some(vec!["spec/**".into()]);
        }
        corpus.index(&manifest(vec![with_globs]));
        assert_eq!(
            roles(&corpus),
            [
                ("spec/token_spec.rb".to_owned(), "test"),
                ("tests/token.rb".to_owned(), "source"),
            ]
        );

        // No file changed, so nothing is rewritten; the roles still follow
        // the manifest, back on the conventions.
        let summary = corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(summary.written, 0);
        assert_eq!(
            roles(&corpus),
            [
                ("spec/token_spec.rb".to_owned(), "source"),
                ("tests/token.rb".to_owned(), "test"),
            ]
        );
    }

    #[test]
    fn sources_the_run_does_not_index_are_removed() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));

        let summary = corpus.index_skipping(
            &manifest(vec![local(&repo, Some("app"))]),
            &[("local", "app")],
        );
        assert_eq!(summary.removed_sources, ["app"]);
        assert_eq!(
            summary.skipped_sources,
            [("app".to_owned(), "excluded by the manifest's policy")]
        );
        assert!(corpus.chunk_ids().is_empty());
        assert_eq!(corpus.matches("token"), 0);
    }

    #[test]
    fn the_name_defaults_to_the_directory_and_must_be_unique() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, None)]));
        let dir = repo.path().canonicalize().unwrap();
        let name: String = corpus
            .sql()
            .query_row("SELECT name FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(name, dir.file_name().unwrap().to_str().unwrap());

        let twice = manifest(vec![local(&repo, Some("app")), local(&repo, Some("app"))]);
        let err = corpus.try_index(&twice).unwrap_err();
        assert!(
            matches!(&err, Error::DuplicateSource { name } if name == "app"),
            "{err:?}"
        );
    }

    #[test]
    fn a_git_source_max_file_size_skips_larger_files() {
        let repo = fixture();
        repo.write("big.txt", "word ".repeat(40));
        repo.commit_all(&["big.txt"]);
        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        let mut source = git(&remote, &commit);
        let Source::Git(ref mut g) = source else {
            unreachable!()
        };
        g.max_file_size = Some(150);
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![source]));

        assert_eq!(summary.skipped[&SkipReason::Oversized], 1);
        assert!(!corpus.chunk_ids().contains_key("big.txt"));

        let corpus = Corpus::new();
        corpus.index(&manifest(vec![git(&remote, &commit)]));
        assert!(corpus.chunk_ids().contains_key("big.txt"));
    }

    #[test]
    fn a_file_read_stops_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), "12345").unwrap();
        assert!(matches!(read(dir.path(), "f", 5).unwrap(), Read::Bytes(b) if b == b"12345"));
        assert!(matches!(read(dir.path(), "f", 4).unwrap(), Read::TooBig));
        assert!(matches!(read(dir.path(), "gone", 4).unwrap(), Read::Gone));
    }

    #[test]
    fn a_row_too_big_for_sqlite_skips_the_file_and_the_run_goes_on() {
        let repo = fixture();
        repo.write("big.txt", "word ".repeat(400));
        repo.commit_all(&["big.txt"]);
        let corpus = Corpus::new();
        let mut store = Store::open_read_write(&corpus.path()).unwrap();
        store.set_length_limit(1000).unwrap();
        let summary = index_corpus(
            &mut store,
            &manifest(vec![local(&repo, Some("app"))]),
            None,
            &WalkOptions::default(),
            &Fetcher::new(corpus.dir.path().join("cache")),
            &Clones::new(corpus.dir.path().join("repos")),
            &BTreeSet::new(),
        )
        .unwrap();

        assert_eq!(summary.skipped[&SkipReason::Oversized], 1);
        assert_eq!(
            corpus.chunk_ids().keys().collect::<Vec<_>>(),
            ["README.md", "notes.txt", "src/lib.rs"]
        );
    }

    #[test]
    fn indexes_a_git_source_at_its_pinned_commit() {
        let repo = fixture();
        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        // The checkout the remote was pushed from has moved on; the pin hasn't.
        repo.write("src/lib.rs", "pub fn unpushed() {}\n");
        repo.commit_all(&["src/lib.rs"]);
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![git(&remote, &commit)]));

        assert_eq!((summary.written, summary.chunks), (3, 4));
        assert!(summary.skipped_sources.is_empty());
        let source: (String, String, String, String) = corpus
            .sql()
            .query_row("SELECT name, kind, url, revision FROM source", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap();
        // The name is the URL's last segment: the remote's directory name.
        let dir = remote.url().rsplit('/').next().unwrap().to_owned();
        assert_eq!(source, (dir, "git".into(), remote.url(), commit));
        assert_eq!(corpus.matches("symbol:validate"), 1);
        assert_eq!(corpus.matches("symbol:unpushed"), 0);
        assert!(dirty(&corpus).iter().all(|(_, dirty)| !dirty));
    }

    #[test]
    fn reindexing_a_git_source_at_a_new_commit_rewrites_only_what_changed() {
        let repo = fixture();
        let remote = Remote::new();
        let first = repo.push(&remote, "main");
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![git(&remote, &first)]));
        let before = corpus.chunk_ids();

        repo.write("src/lib.rs", "pub fn refresh_session() {}\n");
        repo.git(&["rm", "-q", "notes.txt"]);
        repo.commit_all(&["src/lib.rs"]);
        let second = repo.push(&remote, "main");
        let summary = corpus.index(&manifest(vec![git(&remote, &second)]));

        assert_eq!(
            (summary.written, summary.unchanged, summary.removed),
            (1, 1, 1)
        );
        let after = corpus.chunk_ids();
        assert_eq!(after["README.md"], before["README.md"]);
        assert!(!after.contains_key("notes.txt"));
        assert_eq!(corpus.matches("symbol:refresh"), 1);
        assert_eq!(corpus.matches("symbol:validate"), 0);
        let revision: String = corpus
            .sql()
            .query_row("SELECT revision FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(revision, second);
        assert!(dirty(&corpus).iter().all(|(_, dirty)| !dirty));

        // Pinning the first commit again brings its files back.
        let summary = corpus.index(&manifest(vec![git(&remote, &first)]));
        assert_eq!(
            (summary.written, summary.unchanged, summary.removed),
            (2, 1, 0)
        );
    }

    /// A local fixture, a fetched spec and a local guidance file, all in
    /// one manifest, with the server and directory that serve them.
    fn every_kind() -> (Repo, Server, tempfile::TempDir, Manifest) {
        let repo = fixture();
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let rules_dir = tempfile::tempdir().unwrap();
        let file = rules_dir.path().join("RULES.md");
        std::fs::write(&file, RULES).unwrap();
        let manifest = manifest(vec![
            local(&repo, Some("app")),
            document(server.url("/rfc9449.html"), &sha256(SPEC)),
            Source::Guidance(guidance(Some(file), None, None)),
        ]);
        (repo, server, rules_dir, manifest)
    }

    /// Each document's (path, chunker_version, terms_version), by path.
    fn versions(corpus: &Corpus) -> Vec<(String, u32, u32)> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare("SELECT path, chunker_version, terms_version FROM document ORDER BY path")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn the_pins_are_git_commits_document_hashes_and_pinned_guidance() {
        let repo = fixture();
        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        let mut excluded = git(&remote, &commit);
        if let Source::Git(g) = &mut excluded {
            g.name = Some("skipped".into());
        }
        let pinned = guidance(None, Some("https://x/rules.md".into()), Some("cc".into()));
        let mut unpinned = guidance(Some("RULES.md".into()), None, None);
        unpinned.name = "local-rules".into();
        let mut upstream = git(&remote, &commit);
        if let Source::Git(g) = &mut upstream {
            g.name = Some("upstream".into());
        }
        let manifest = manifest(vec![
            local(&repo, Some("app")),
            upstream,
            excluded,
            document("https://x/rfc9449.html".into(), "aa"),
            Source::Guidance(pinned),
            Source::Guidance(unpinned),
        ]);
        let pin = |source: &str, revision: &str| ManifestPin {
            source: source.into(),
            revision: revision.into(),
        };
        assert_eq!(
            pins(
                &manifest,
                &BTreeSet::from([("git".to_owned(), "skipped".to_owned())])
            ),
            [
                pin("upstream", &commit),
                pin("rfc9449", "aa"),
                pin("house-rules", "cc"),
            ]
        );
        // A manifest that can't be read gives none.
        assert_eq!(manifest_pins(Path::new("/nonexistent/m.toml")), None);
    }

    #[test]
    fn manifest_pins_reads_only_a_small_regular_file_at_an_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let text = "name = \"demo\"\n\n[[source]]\nurl = \"https://x/app.git\"\n\
                    commit = \"0123456789abcdef0123456789abcdef01234567\"\n";
        let good = dir.path().join("demo.toml");
        std::fs::write(&good, text).unwrap();
        assert_eq!(
            manifest_pins(&good),
            Some(vec![ManifestPin {
                source: "app".into(),
                revision: "0123456789abcdef0123456789abcdef01234567".into(),
            }])
        );

        // Relative, a directory, a device, a FIFO (which would block an
        // open), and a file past the cap all give none, at once.
        assert_eq!(manifest_pins(Path::new("demo.toml")), None);
        assert_eq!(manifest_pins(dir.path()), None);
        assert_eq!(manifest_pins(Path::new("/dev/zero")), None);
        let fifo = dir.path().join("fifo.toml");
        mkfifo(&fifo);
        assert_eq!(manifest_pins(&fifo), None);
        let big = dir.path().join("big.toml");
        let padding = "#".repeat(MAX_MANIFEST_SIZE as usize);
        std::fs::write(&big, format!("{text}{padding}\n")).unwrap();
        assert_eq!(manifest_pins(&big), None);
    }

    /// Makes a FIFO with no writer at `path`.
    fn mkfifo(path: &Path) {
        let made = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap();
        assert!(made.success());
    }

    /// Runs `f` on its own thread and fails the test if it takes over five
    /// seconds: a blocked `open(2)` would otherwise hang the test run.
    fn within_five_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (send, recv) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(f()));
        recv.recv_timeout(std::time::Duration::from_secs(5))
            .expect("the call blocked")
    }

    #[test]
    fn manifest_pins_never_waits_on_a_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("fifo.toml");
        mkfifo(&fifo);
        // The open after the path check, as a FIFO swapped in after that
        // check meets it: a plain `File::open` of a FIFO waits for a writer
        // that never comes.
        let path = fifo.clone();
        assert!(within_five_seconds(move || open_checked(&path).is_none()));
        let path = fifo.clone();
        assert_eq!(within_five_seconds(move || manifest_pins(&path)), None);
    }

    #[test]
    fn manifest_pins_never_opens_a_fifo() {
        use std::os::unix::fs::OpenOptionsExt as _;

        // Opening has side effects even when the read is refused: opening a
        // FIFO releases a writer waiting on it (as opening a tty or a tape
        // device acts on the device). A path that names no regular file is
        // turned away before any open.
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("fifo.toml");
        mkfifo(&fifo);
        let (opened, writer_opened) = std::sync::mpsc::channel();
        let path = fifo.clone();
        let writer = std::thread::spawn(move || {
            // Blocks until something opens the FIFO for reading.
            let file = std::fs::OpenOptions::new().write(true).open(&path);
            opened.send(()).unwrap();
            drop(file);
        });

        let path = fifo.clone();
        assert_eq!(within_five_seconds(move || manifest_pins(&path)), None);
        assert!(
            writer_opened
                .recv_timeout(std::time::Duration::from_millis(500))
                .is_err(),
            "manifest_pins opened the FIFO"
        );

        // Release the writer: open the FIFO for reading ourselves.
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
            .unwrap();
        writer_opened
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        writer.join().unwrap();
    }

    #[test]
    fn a_version_bump_resplits_only_the_documents_behind_it() {
        let (_repo, _server, _rules, manifest) = every_kind();
        let corpus = Corpus::new();
        let first = corpus.index(&manifest);
        assert_eq!(first.written, 5);
        let current = |path: &str| (path.to_owned(), CHUNKER_VERSION, TERMS_VERSION);
        let all_current = vec![
            current("README.md"),
            current("house-rules"),
            current("notes.txt"),
            current("rfc9449"),
            current("src/lib.rs"),
        ];
        assert_eq!(versions(&corpus), all_current);
        let fresh = corpus.contents();
        let before = corpus.chunk_ids();

        // As a later build would find them: a code file and the spec split
        // by an older chunker, the guidance's terms made by older rules.
        corpus
            .sql()
            .execute_batch(
                "UPDATE document SET chunker_version = 0 WHERE path IN ('src/lib.rs', 'rfc9449');
                 UPDATE document SET terms_version = 0 WHERE path = 'house-rules';",
            )
            .unwrap();
        let again = corpus.index(&manifest);
        assert_eq!((again.written, again.unchanged), (3, 2));
        assert_eq!(versions(&corpus), all_current);
        // The others kept their rows; the three were written anew, and the
        // store is as a fresh index of the same pins.
        let after = corpus.chunk_ids();
        for path in ["README.md", "notes.txt"] {
            assert_eq!(after[path], before[path], "{path}");
        }
        for path in ["src/lib.rs", "rfc9449", "house-rules"] {
            assert_ne!(after[path], before[path], "{path}");
        }
        assert_eq!(corpus.contents(), fresh);

        // Nothing is behind now.
        let third = corpus.index(&manifest);
        assert_eq!((third.written, third.unchanged), (0, 5));
    }

    #[test]
    fn reindexing_at_a_new_commit_matches_a_fresh_index() {
        let repo = fixture();
        repo.write(
            "src/session.rs",
            "pub fn open_session() {}\n\npub fn refresh_session() {}\n\n\
             pub fn close_session() {}\n\npub fn expire_session() {}\n",
        );
        repo.write(
            "docs/guide.md",
            "# Guide\n\n## Tokens\n\nValidate each token.\n\n## Sessions\n\n\
             Refresh the session hourly.\n\n## Logging\n\nLog every refresh.\n",
        );
        repo.commit_all(&["src/session.rs", "docs/guide.md"]);
        let remote = Remote::new();
        let first = repo.push(&remote, "main");

        repo.write(
            "src/lib.rs",
            "pub fn validate_token() {}\n\npub fn refresh_token() {}\n",
        );
        repo.git(&["rm", "-q", "notes.txt"]);
        repo.write(
            "src/session.rs",
            "pub fn open_session() {}\n\npub fn refresh_session() {}\n\n\
             pub fn expire_session() {}\n",
        );
        repo.write("src/audit.rs", "pub fn log_refresh() {}\n");
        repo.commit_all(&["src/lib.rs", "src/session.rs", "src/audit.rs"]);
        let second = repo.push(&remote, "main");

        let reindexed = Corpus::new();
        reindexed.index(&manifest(vec![git(&remote, &first)]));
        reindexed.index(&manifest(vec![git(&remote, &second)]));
        let fresh = Corpus::new();
        fresh.index(&manifest(vec![git(&remote, &second)]));

        assert_eq!(reindexed.contents(), fresh.contents());
        for text in ["validate token", "refresh session", "hourly", "log refresh"] {
            assert_eq!(reindexed.search(text), fresh.search(text), "{text}");
        }
    }

    /// The SCIP fixture crate, committed, and its rust-analyzer index.
    fn scip_fixture() -> (Repo, PathBuf) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scip/app");
        let repo = Repo::new();
        for path in ["src/lib.rs", "src/client.rs"] {
            repo.write(path, std::fs::read(dir.join(path)).unwrap());
        }
        repo.commit_all(&["src/lib.rs", "src/client.rs"]);
        (repo, dir.join("index.scip"))
    }

    fn with_scip(source: Source, index: Option<&Path>) -> Source {
        match source {
            Source::Local(mut local) => {
                local.scip = index.map(Path::to_owned);
                Source::Local(local)
            }
            other => other,
        }
    }

    #[test]
    fn a_scip_index_gives_its_symbols_and_edges() {
        let (repo, index) = scip_fixture();
        let corpus = Corpus::new();
        let summary = corpus.index(&manifest(vec![with_scip(
            local(&repo, Some("app")),
            Some(&index),
        )]));
        let (name, scip) = &summary.scip[0];
        assert_eq!(name, "app");
        assert_eq!(scip.documents, 2);
        // login, relogin, Client, new, validate and check.
        assert_eq!(scip.matched, 6);
        assert_eq!(
            (scip.missing_documents, scip.past_end, scip.conflicts),
            (0, 0, 0)
        );
        assert!(
            summary
                .to_string()
                .contains("scip app: 2 documents, 6 symbols given SCIP IDs")
        );

        let store = Store::open_read_only(&corpus.path()).unwrap();
        let login = store.definition("login", true).unwrap();
        assert_eq!(login.results[0].providers, ["scip", "treesitter"]);
        assert_eq!(login.results[0].confidence, 3);
        let callers = store
            .graph(&codecite_core::GraphQuery {
                symbol: "check",
                direction: codecite_core::Direction::Callers,
                depth: 3,
                min_confidence: 0,
                allow_stale: true,
            })
            .unwrap();
        let names: Vec<(&str, u32)> = callers
            .results
            .iter()
            .map(|n| (n.name.as_str(), n.distance))
            .collect();
        assert_eq!(names, [("validate", 1), ("login", 2), ("relogin", 3)]);
        let refs = store.references("Client.validate", 0, true).unwrap();
        assert_eq!(refs.total, 1);
        assert!(
            refs.results[0].citation.ends_with(":src/lib.rs#L10"),
            "{refs:?}"
        );
        assert_eq!(refs.results[0].text, "    client.validate(token)");
    }

    #[test]
    fn reindexing_with_scip_matches_a_fresh_index() {
        let (repo, index) = scip_fixture();
        let with = manifest(vec![with_scip(local(&repo, Some("app")), Some(&index))]);
        let without = manifest(vec![local(&repo, Some("app"))]);

        let twice = Corpus::new();
        twice.index(&with);
        twice.index(&with);
        let fresh = Corpus::new();
        fresh.index(&with);
        assert_eq!(twice.contents(), fresh.contents());

        // Taking the index away gives back tree-sitter's symbols.
        twice.index(&without);
        let plain = Corpus::new();
        plain.index(&without);
        assert_eq!(twice.contents(), plain.contents());

        // And adding it to an unchanged tree applies it.
        twice.index(&with);
        assert_eq!(twice.contents(), fresh.contents());

        // A changed file is rewritten and gets the SCIP layer again.
        repo.write(
            "src/lib.rs",
            format!(
                "{}\n",
                std::fs::read_to_string(repo.path().join("src/lib.rs")).unwrap()
            ),
        );
        repo.commit_all(&["src/lib.rs"]);
        twice.index(&with);
        let fresh = Corpus::new();
        fresh.index(&with);
        assert_eq!(twice.contents(), fresh.contents());
    }

    #[test]
    fn reindexing_with_a_changed_scip_index_matches_a_fresh_index() {
        let (repo, index) = scip_fixture();
        let dir = tempfile::tempdir().unwrap();
        let smaller = dir.path().join("smaller.scip");
        std::fs::write(
            &smaller,
            crate::scip::without_document(&std::fs::read(&index).unwrap(), "src/lib.rs"),
        )
        .unwrap();
        let changed = manifest(vec![with_scip(local(&repo, Some("app")), Some(&smaller))]);
        let reindexed = Corpus::new();
        reindexed.index(&manifest(vec![with_scip(
            local(&repo, Some("app")),
            Some(&index),
        )]));
        reindexed.index(&changed);
        let fresh = Corpus::new();
        fresh.index(&changed);
        assert_eq!(reindexed.contents(), fresh.contents());
    }

    #[test]
    fn removing_the_source_that_held_an_id_matches_a_fresh_index() {
        // Two checkouts of one crate with one index: the same SCIP IDs.
        let (first, index) = scip_fixture();
        let (second, _) = scip_fixture();
        let both = manifest(vec![
            with_scip(local(&first, Some("first")), Some(&index)),
            with_scip(local(&second, Some("second")), Some(&index)),
        ]);
        let only_second = manifest(vec![with_scip(
            local(&second, Some("second")),
            Some(&index),
        )]);
        let corpus = Corpus::new();
        let summary = corpus.index(&both);
        let (name, second_scip) = &summary.scip[1];
        assert_eq!(name, "second");
        assert_eq!(second_scip.conflicting_sources, ["first"]);
        assert!(
            summary.to_string().contains("IDs already defined by first"),
            "{summary}"
        );

        corpus.index(&only_second);
        let fresh = Corpus::new();
        fresh.index(&only_second);
        assert_eq!(corpus.contents(), fresh.contents());
    }

    #[test]
    fn a_scip_pin_is_checked_and_an_unpinned_index_is_named() {
        let (repo, index) = scip_fixture();
        let pinned = |pin: Option<String>| {
            let Source::Local(mut local) = with_scip(local(&repo, Some("app")), Some(&index))
            else {
                unreachable!()
            };
            local.scip_sha256 = pin;
            manifest(vec![Source::Local(local)])
        };
        let corpus = Corpus::new();
        assert_eq!(corpus.index(&pinned(None)).unpinned_scip, ["app"]);
        let actual = crate::fetch::hex(&Sha256::digest(std::fs::read(&index).unwrap()));
        assert!(corpus.index(&pinned(Some(actual))).unpinned_scip.is_empty());

        let fresh = Corpus::new();
        let err = fresh.try_index(&pinned(Some("0".repeat(64)))).unwrap_err();
        assert!(
            matches!(err, Error::ScipChanged { ref name, .. } if name == "app"),
            "{err:?}"
        );
        let sources: i64 = fresh
            .sql()
            .query_row("SELECT count(*) FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sources, 0);
    }

    #[test]
    fn a_bad_scip_index_stops_the_run_before_anything_is_written() {
        let (repo, _) = scip_fixture();
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.scip");
        std::fs::write(&junk, b"\xff\xff\xff").unwrap();
        for index in [dir.path().join("missing.scip"), junk] {
            let corpus = Corpus::new();
            let err = corpus
                .try_index(&manifest(vec![with_scip(
                    local(&repo, Some("app")),
                    Some(&index),
                )]))
                .unwrap_err();
            assert!(
                matches!(err, Error::Scip { ref name, .. } if name == "app"),
                "{err:?}"
            );
            assert!(
                err.to_string().contains("can't read the SCIP index"),
                "{err}"
            );
            let sources: i64 = corpus
                .sql()
                .query_row("SELECT count(*) FROM source", [], |row| row.get(0))
                .unwrap();
            assert_eq!(sources, 0);
        }
    }

    #[test]
    fn equal_scores_rank_in_citation_order_whatever_was_indexed_first() {
        let repo = Repo::new();
        repo.write("b.rs", "pub fn tied() {}\n");
        repo.commit_all(&["b.rs"]);
        let reindexed = Corpus::new();
        let manifest = manifest(vec![local(&repo, Some("app"))]);
        reindexed.index(&manifest);
        // `a.rs` is written second, so its chunk has the higher ID.
        repo.write("a.rs", "pub fn tied() {}\n");
        repo.commit_all(&["a.rs"]);
        reindexed.index(&manifest);
        let fresh = Corpus::new();
        fresh.index(&manifest);

        let results = reindexed.search("tied");
        let paths: Vec<_> = results
            .iter()
            .map(|(c, _)| c.split_once(':').unwrap().1)
            .collect();
        assert_eq!(paths, ["a.rs#L1", "b.rs#L1"]);
        assert_eq!(results[0].1, results[1].1);
        assert_eq!(results, fresh.search("tied"));
    }

    #[test]
    fn a_missing_commit_stops_the_run_before_any_write() {
        let repo = fixture();
        let remote = Remote::new();
        repo.push(&remote, "main");
        let corpus = Corpus::new();
        let missing = "0123456789abcdef0123456789abcdef01234567";
        let manifest = manifest(vec![local(&repo, Some("app")), git(&remote, missing)]);

        let err = corpus.try_index(&manifest).unwrap_err();
        assert!(
            matches!(&err, Error::Clone(crate::CloneError::CommitNotFound { commit, .. })
                if commit == missing),
            "{err:?}"
        );
        let sources: i64 = corpus
            .sql()
            .query_row("SELECT count(*) FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sources, 0);
    }

    #[test]
    fn git_sources_are_named_by_url_and_excluded_ones_are_not_cloned() {
        let remote = Remote::new();
        let mut source = git(&remote, "0123456789abcdef0123456789abcdef01234567");
        let Source::Git(g) = &mut source else {
            unreachable!()
        };
        for (url, name) in [
            (
                "https://github.com/acme/identity-model.git",
                "identity-model",
            ),
            ("https://github.com/acme/identity-model/", "identity-model"),
            ("git@github.com:acme/tools.git", "tools"),
            ("file:///srv/git/app", "app"),
            ("/", "git"),
        ] {
            g.url = url.into();
            assert_eq!(git_name(g), name, "{url}");
        }
        g.name = Some("client".into());
        assert_eq!(git_name(g), "client");

        let corpus = Corpus::new();
        let summary = corpus.index_skipping(&manifest(vec![source]), &[("git", "client")]);
        assert_eq!(
            summary.skipped_sources,
            [("client".to_owned(), "excluded by the manifest's policy")]
        );
        assert!(!corpus.dir.path().join("repos").exists());
    }

    #[test]
    fn a_document_is_indexed_as_sections_and_steps() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let manifest = manifest(vec![document(server.url("/rfc9449.html"), &sha256(SPEC))]);

        let summary = corpus.index(&manifest);
        assert_eq!((summary.downloaded, summary.written), (1, 1));
        // Six sections, and two steps in §4.3.
        assert_eq!(summary.chunks, 8);
        assert!(summary.skipped_sources.is_empty());
        let source: (String, String, String, bool) = corpus
            .sql()
            .query_row(
                "SELECT name, kind, revision, is_current FROM source",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            source,
            (
                "rfc9449".to_owned(),
                "document".to_owned(),
                sha256(SPEC),
                true,
            )
        );

        let chunks: Vec<SpecRow> = {
            let conn = corpus.sql();
            let mut stmt = conn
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
        let row = |kind: &str,
                   number: &str,
                   anchor: Option<&str>,
                   parent: Option<&str>,
                   strength: Option<&str>| {
            (
                kind.to_owned(),
                number.to_owned(),
                anchor.map(str::to_owned),
                parent.map(str::to_owned),
                strength.map(str::to_owned),
            )
        };
        assert_eq!(
            chunks,
            [
                row("section", "1", Some("section-1"), None, None),
                row("section", "4", Some("section-4"), None, None),
                row(
                    "section",
                    "4.3",
                    Some("section-4.3"),
                    Some("4"),
                    Some("MUST")
                ),
                row("step", "1", None, Some("4.3"), None),
                row("step", "2", None, Some("4.3"), None),
                row(
                    "section",
                    "4.3.1",
                    Some("section-4.3.1"),
                    Some("4.3"),
                    Some("MAY")
                ),
                row("section", "A", Some("appendix-A"), None, None),
                row("section", "A.1", Some("appendix-A.1"), Some("A"), None),
            ]
        );
        // Spec text is searchable like code: §4.3 and its second step.
        assert_eq!(corpus.matches("jose"), 2);
        assert_eq!(corpus.matches("path:rfc9449"), 8);
    }

    #[test]
    fn reindexing_an_unchanged_pin_is_a_no_op() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let manifest = manifest(vec![document(server.url("/rfc9449.html"), &sha256(SPEC))]);
        corpus.index(&manifest);
        let before = corpus.chunk_ids();

        let second = corpus.index(&manifest);
        assert_eq!((second.downloaded, second.cached), (0, 1));
        assert_eq!((second.written, second.unchanged, second.chunks), (0, 1, 0));
        assert!(second.removed_sources.is_empty());
        assert_eq!(corpus.chunk_ids(), before);
        assert_eq!(server.requests(), 1);
    }

    #[test]
    fn two_versions_of_one_document_are_both_indexed() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let current = document(server.url("/rfc9449.html"), &sha256(SPEC));
        let old = old_version(&server);
        let summary = corpus.index(&manifest(vec![current.clone(), old]));
        assert_eq!((summary.written, summary.chunks), (2, 16));

        let versions: Vec<(String, bool, Option<String>)> = {
            let conn = corpus.sql();
            let mut stmt = conn
                .prepare(
                    "SELECT revision, is_current, obsoleted_by FROM source
                     WHERE name = 'rfc9449' ORDER BY is_current",
                )
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let old_sha = sha256(&SPEC.replace("is a JWT", "is a signed JWT"));
        assert_eq!(
            versions,
            [
                (old_sha.clone(), false, Some("rfc9449bis".to_owned())),
                (sha256(SPEC), true, None)
            ]
        );
        assert_eq!(corpus.matches("signed"), 1);

        // Unpinning the old version deletes it and everything stored for it.
        let summary = corpus.index(&manifest(vec![current]));
        assert_eq!(
            summary.removed_sources,
            [format!("rfc9449@sha256:{}", &old_sha[..12])]
        );
        assert_eq!(corpus.matches("signed"), 0);
        assert_eq!(corpus.matches("jose"), 2);
    }

    /// A page in no spec layout, with headings `Release notes`, `v2`
    /// and `v1`, a nav bar and a script.
    const PLAIN: &str = include_str!("../tests/fixtures/document/plain.html");

    /// The stored document's (language, text), and its chunks as (kind,
    /// number, anchor, title), in order.
    type GenericRows = (
        (Option<String>, Option<String>),
        Vec<(String, Option<String>, Option<String>, Option<String>)>,
    );

    fn generic_rows(corpus: &Corpus) -> GenericRows {
        let conn = corpus.sql();
        let document = conn
            .query_row(
                "SELECT d.language, t.text FROM document d
                 LEFT JOIN document_text t ON t.document_id = d.id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let mut stmt = conn
            .prepare("SELECT kind, number, anchor, title FROM chunk ORDER BY id")
            .unwrap();
        let chunks = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        (document, chunks)
    }

    #[test]
    fn a_page_that_is_not_a_spec_is_indexed_as_a_document() {
        let server = Server::start();
        server.set("/notes.html", PLAIN);
        let corpus = Corpus::new();
        let manifest = manifest(vec![document(server.url("/notes.html"), &sha256(PLAIN))]);

        let summary = corpus.index(&manifest);
        assert_eq!((summary.downloaded, summary.written), (1, 1));
        let ((language, text), chunks) = generic_rows(&corpus);
        assert_eq!(language.as_deref(), Some("html"));
        let text = text.expect("a generic document stores its text");
        assert!(text.starts_with("Release notes\n"), "{text}");
        assert!(!text.contains("Home"), "{text}");
        let sections: Vec<(Option<String>, Option<String>)> = chunks
            .iter()
            .filter(|(kind, ..)| kind == "section")
            .map(|(_, _, anchor, title)| (anchor.clone(), title.clone()))
            .collect();
        assert_eq!(
            sections,
            [
                (Some("release-notes".into()), Some("Release notes".into())),
                (Some("v2".into()), Some("Version 2".into())),
                (Some("v1".into()), Some("Version 1".into())),
            ]
        );
        assert!(
            chunks
                .iter()
                .all(|(kind, number, ..)| (kind == "section" || kind == "window")
                    && number.is_none()),
            "{chunks:?}"
        );
        // Its chunks are in the one full-text table search ranks.
        assert!(corpus.matches("release") > 0);

        // The same pin again is stored already.
        let again = corpus.index(&manifest);
        assert_eq!((again.unchanged, again.written), (1, 0));
    }

    /// [`document`] with no adapter: the page is split at its headings.
    fn generic_document(url: String, sha256: &str) -> Source {
        let mut source = document(url, sha256);
        if let Source::Document(d) = &mut source {
            d.adapter = None;
        }
        source
    }

    #[test]
    fn a_spec_page_is_read_as_a_spec_only_through_the_adapter() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let url = server.url("/rfc9449.html");
        let generic = manifest(vec![generic_document(url.clone(), &sha256(SPEC))]);
        let spec = manifest(vec![document(url, &sha256(SPEC))]);
        let numbered = |corpus: &Corpus| -> Vec<String> {
            generic_rows(corpus)
                .1
                .into_iter()
                .filter_map(|(_, number, ..)| number)
                .collect()
        };

        // Without the adapter an RFC is a generic document: it keeps its
        // text and its chunks carry no section numbers.
        corpus.index(&generic);
        let ((language, text), chunks) = generic_rows(&corpus);
        assert_eq!(language.as_deref(), Some("html"));
        assert!(text.is_some());
        assert!(numbered(&corpus).is_empty(), "{chunks:?}");

        // Naming the adapter re-splits the same bytes into sections.
        let summary = corpus.index(&spec);
        assert_eq!((summary.unchanged, summary.written), (0, 1));
        let ((language, text), _) = generic_rows(&corpus);
        assert_eq!((language, text), (None, None));
        assert!(numbered(&corpus).contains(&"4.3".to_owned()));
        let again = corpus.index(&spec);
        assert_eq!((again.unchanged, again.written), (1, 0));

        // Dropping it again stores the generic split back.
        let summary = corpus.index(&generic);
        assert_eq!((summary.unchanged, summary.written), (0, 1));
        assert!(generic_rows(&corpus).0.1.is_some());
        assert!(numbered(&corpus).is_empty());
    }

    #[test]
    fn a_page_the_spec_adapter_refuses_is_reported_and_read_once() {
        let server = Server::start();
        server.set("/notes.html", PLAIN);
        let corpus = Corpus::new();
        let url = server.url("/notes.html");
        let generic = manifest(vec![generic_document(url.clone(), &sha256(PLAIN))]);
        let spec = manifest(vec![document(url, &sha256(PLAIN))]);

        // Stored without the adapter first: no refusal to report.
        let summary = corpus.index(&generic);
        assert!(summary.spec_refused.is_empty(), "{summary:?}");

        // Naming the adapter reads the page once, finds no spec layout,
        // leaves the generic split stored and says so.
        SPEC_READS.set(0);
        let summary = corpus.index(&spec);
        assert_eq!(summary.spec_refused, ["rfc9449"]);
        assert_eq!((summary.unchanged, summary.written), (1, 0));
        assert_eq!(SPEC_READS.get(), 1);
        assert!(summary.to_string().contains(
            "document rfc9449 is not in a spec layout the spec adapter reads, so it is a generic document"
        ));

        // The next run knows the answer without reading the page again.
        let again = corpus.index(&spec);
        assert_eq!(again.spec_refused, ["rfc9449"]);
        assert_eq!((again.unchanged, again.written), (1, 0));
        assert_eq!(SPEC_READS.get(), 1);

        // A fresh corpus writes the generic split, reports it, and keeps
        // the answer too.
        let fresh = Corpus::new();
        SPEC_READS.set(0);
        let summary = fresh.index(&spec);
        assert_eq!(summary.spec_refused, ["rfc9449"]);
        assert_eq!((summary.unchanged, summary.written), (0, 1));
        assert!(generic_rows(&fresh).0.1.is_some());
        let again = fresh.index(&spec);
        assert_eq!(again.spec_refused, ["rfc9449"]);
        assert_eq!((again.unchanged, again.written), (1, 0));
        assert_eq!(SPEC_READS.get(), 1);
    }

    #[test]
    fn a_spec_whose_manifest_drops_the_adapter_is_reported() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let url = server.url("/rfc9449.html");
        let spec = manifest(vec![document(url.clone(), &sha256(SPEC))]);
        let generic = manifest(vec![generic_document(url, &sha256(SPEC))]);

        let summary = corpus.index(&spec);
        assert!(summary.spec_adapter_dropped.is_empty(), "{summary:?}");
        // A manifest from before the adapter existed: the stored spec is
        // split generic again, and the run says how to keep its sections.
        let summary = corpus.index(&generic);
        assert_eq!(summary.spec_adapter_dropped, ["rfc9449"]);
        assert!(summary.to_string().contains(
            "document rfc9449 was read as a spec and is now a generic document: give it adapter = \"spec\" to keep its sections"
        ));
        // Once it is generic there is nothing more to say.
        let again = corpus.index(&generic);
        assert!(again.spec_adapter_dropped.is_empty(), "{again:?}");
    }

    #[test]
    fn a_markdown_page_is_indexed_as_markdown() {
        let server = Server::start();
        let page = "# Notes\n\nSome text.\n\n## Usage\n\nRun it.\n";
        server.set("/notes.md", page);
        let corpus = Corpus::new();
        let manifest = manifest(vec![document(server.url("/notes.md"), &sha256(page))]);

        corpus.index(&manifest);
        let ((language, text), chunks) = generic_rows(&corpus);
        assert_eq!(language.as_deref(), Some("markdown"));
        assert_eq!(text.as_deref(), Some(page));
        let anchors: Vec<Option<String>> = chunks
            .iter()
            .filter(|(kind, ..)| kind == "section")
            .map(|(_, _, anchor, _)| anchor.clone())
            .collect();
        assert_eq!(anchors, [Some("notes".into()), Some("usage".into())]);
    }

    #[test]
    fn a_local_source_may_not_share_a_document_name() {
        let repo = fixture();
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let manifest = manifest(vec![
            local(&repo, Some("rfc9449")),
            document(server.url("/rfc9449.html"), &sha256(SPEC)),
        ]);
        let err = corpus.try_index(&manifest).unwrap_err();
        assert!(
            matches!(&err, Error::DuplicateSource { name } if name == "rfc9449"),
            "{err:?}"
        );
    }

    #[test]
    fn a_changed_document_stops_the_run_before_any_write() {
        let repo = fixture();
        let server = Server::start();
        server.set("/rfc9449.html", "<h1>RFC 9449, edited</h1>\n");
        let corpus = Corpus::new();
        let manifest = manifest(vec![
            local(&repo, Some("app")),
            document(server.url("/rfc9449.html"), &sha256(SPEC)),
        ]);

        let err = corpus.try_index(&manifest).unwrap_err();
        assert!(
            matches!(&err, Error::Fetch(crate::FetchError::Mismatch { name, .. }) if name == "rfc9449"),
            "{err:?}"
        );
        let sources: i64 = corpus
            .sql()
            .query_row("SELECT count(*) FROM source", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sources, 0);
    }

    #[test]
    fn aliases_are_stored_and_name_one_document() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let corpus = Corpus::new();
        let mut doc = document(server.url("/rfc9449.html"), &sha256(SPEC));
        if let Source::Document(d) = &mut doc {
            d.aliases = vec!["DPoP".into(), "OAuth  DPoP".into()];
        }
        corpus.index(&manifest(vec![doc.clone()]));
        let store = Store::open_read_only(&corpus.path()).unwrap();
        let pairs = store.aliases().unwrap();
        let aliases: codecite_spec::SpecAliases = pairs
            .iter()
            .map(|(alias, name)| (alias.as_str(), name.as_str()))
            .collect();
        assert_eq!(aliases.get("dpop"), Some("rfc9449"));
        assert_eq!(aliases.get("OAuth DPoP"), Some("rfc9449"));
        drop(store);

        let mut other = doc.clone();
        if let Source::Document(d) = &mut other {
            d.name = "rfc9450".into();
            d.aliases = vec!["dpop".into()];
        }
        let err = corpus.try_index(&manifest(vec![doc, other])).unwrap_err();
        assert!(
            matches!(&err, Error::DuplicateAlias { alias, first, second }
                if alias == "dpop" && first == "rfc9449" && second == "rfc9450"),
            "{err:?}"
        );
    }

    #[test]
    fn skipped_documents_are_not_fetched() {
        let server = Server::start();
        let corpus = Corpus::new();
        let doc = document(server.url("/rfc9449.html"), &sha256(SPEC));
        let summary = corpus.index_skipping(&manifest(vec![doc]), &[("document", "rfc9449")]);
        assert_eq!(server.requests(), 0);
        assert_eq!(
            summary.skipped_sources,
            [("rfc9449".to_owned(), "excluded by the manifest's policy")]
        );
    }

    #[test]
    fn a_skip_matches_the_kind_as_well_as_the_name() {
        // A git source and a document may share a name: skipping the git
        // source leaves the document indexed, and the other way round.
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let repo = fixture();
        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        let mut upstream = git(&remote, &commit);
        if let Source::Git(g) = &mut upstream {
            g.name = Some("rfc9449".into());
        }
        let manifest = manifest(vec![
            upstream,
            document(server.url("/rfc9449.html"), &sha256(SPEC)),
        ]);
        let corpus = Corpus::new();
        let summary = corpus.index_skipping(&manifest, &[("git", "rfc9449")]);
        assert_eq!(
            summary.skipped_sources,
            [("rfc9449".to_owned(), "excluded by the manifest's policy")]
        );
        assert!(!corpus.dir.path().join("repos").exists());
        assert_eq!(server.requests(), 1);
        let kinds = |corpus: &Corpus| -> Vec<String> {
            corpus
                .sql()
                .prepare("SELECT kind FROM source ORDER BY kind")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(kinds(&corpus), ["document"]);

        let corpus = Corpus::new();
        let summary = corpus.index_skipping(&manifest, &[("document", "rfc9449")]);
        assert_eq!(summary.skipped_sources.len(), 1);
        assert_eq!(kinds(&corpus), ["git"]);
    }

    #[test]
    fn an_empty_skip_set_indexes_every_source() {
        let server = Server::start();
        server.set("/rfc9449.html", SPEC);
        let repo = fixture();
        let corpus = Corpus::new();
        let manifest = manifest(vec![
            local(&repo, Some("app")),
            document(server.url("/rfc9449.html"), &sha256(SPEC)),
        ]);
        let summary = corpus.index_skipping(&manifest, &[]);
        assert!(summary.skipped_sources.is_empty());
        assert_eq!(summary.written, 4);
        let names: Vec<String> = corpus
            .sql()
            .prepare("SELECT name FROM source ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(names, ["app", "rfc9449"]);
    }

    #[test]
    fn summary_prints_each_count() {
        let summary = IndexSummary {
            written: 2,
            unchanged: 5,
            removed: 1,
            chunks: 9,
            downloaded: 1,
            cached: 2,
            skipped: BTreeMap::from([(SkipReason::Ignored, 3), (SkipReason::Binary, 1)]),
            flattened: 2,
            skipped_sources: vec![("client".into(), "excluded by the manifest's policy")],
            removed_sources: vec!["old".into()],
            unpinned_guidance: vec!["rules".into()],
            spec_refused: vec!["notes".into()],
            spec_adapter_dropped: vec!["rfc6749".into()],
            unpinned_scip: vec!["app".into()],
            scip: vec![(
                "app".into(),
                codecite_core::ScipSummary {
                    documents: 2,
                    missing_documents: 1,
                    matched: 6,
                    added: 3,
                    conflicts: 1,
                    taken_over: 0,
                    conflicting_sources: vec!["lib".into()],
                    occurrences: 30,
                    past_end: 2,
                    edges: 12,
                },
            )],
            elapsed: Duration::from_millis(1250),
            embeddings: Embeddings {
                on: true,
                embedded: 4,
                reused: 5,
                removed: 2,
                elapsed: Duration::from_millis(3500),
            },
        };
        assert_eq!(
            summary.to_string(),
            "documents: 2 written, 5 unchanged, 1 removed\n\
             chunks: 9 written\n\
             fetched: 1 downloaded, 2 from the cache\n\
             skipped: 3 ignored, 1 binary\n\
             flattened: 2 files past the chunk-byte cap\n\
             source client not indexed: excluded by the manifest's policy\n\
             source old removed: the run no longer indexes it\n\
             scip app: 2 documents, 6 symbols given SCIP IDs, 3 added, 30 occurrences, 12 edges; \
             1 documents the source doesn't have; 2 past the end of their file; 1 IDs already defined by lib\n\
             scip app is not pinned: give it a scip_sha256 so a changed index stops the run until it is reviewed\n\
             document notes is not in a spec layout the spec adapter reads, so it is a generic document\n\
             document rfc6749 was read as a spec and is now a generic document: give it adapter = \"spec\" to keep its sections\n\
             guidance rules is not pinned: give it a sha256 so a changed rule stops the run until it is reviewed\n\
             embeddings: embedded 4, reused 5, embedding 3.50s, removed 2\n\
             elapsed: 1.25s"
        );
    }

    /// Back-Channel Logout 1.0 with errata set 1, current, and as
    /// published before it, each cut to §2.3–§2.8 of the pinned page.
    const BACKCHANNEL: &str = include_str!("../tests/fixtures/spec/backchannel-1_0.html");
    const BACKCHANNEL_FINAL: &str =
        include_str!("../tests/fixtures/spec/backchannel-1_0-final.html");

    /// Indexes both Back-Channel Logout versions and diffs `section`.
    fn backchannel_diff(section: &str) -> codecite_spec::DiffResult {
        let server = Server::start();
        server.set("/current.html", BACKCHANNEL);
        server.set("/final.html", BACKCHANNEL_FINAL);
        let version = |path: &str, text: &str, current: bool| {
            let mut source = document(server.url(path), &sha256(text));
            if let Source::Document(d) = &mut source {
                d.name = "openid-connect-backchannel-1_0".into();
                d.current = current;
            }
            source
        };
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![
            version("/current.html", BACKCHANNEL, true),
            version("/final.html", BACKCHANNEL_FINAL, false),
        ]));
        let store = Store::open_read_only(&corpus.path()).unwrap();
        codecite_spec::diff(
            &store,
            "openid-connect-backchannel-1_0",
            &codecite_spec::DiffOptions {
                section: Some(section),
                allow_stale: true,
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn backchannel_logout_errata_makes_exp_required() {
        let d = backchannel_diff("2.4");
        let (old, new) = (
            format!(
                "openid-connect-backchannel-1_0@sha256:{}",
                &sha256(BACKCHANNEL_FINAL)[..12]
            ),
            format!(
                "openid-connect-backchannel-1_0@sha256:{}",
                &sha256(BACKCHANNEL)[..12]
            ),
        );
        assert_eq!((&d.from, &d.to), (&old, &new));
        assert_eq!(d.changes.len(), 1, "{:#?}", d.changes);
        let exp = &d.changes[0];
        assert_eq!(exp.change, "added");
        assert!(
            exp.to_text
                .as_deref()
                .unwrap()
                .starts_with("exp\n    REQUIRED. Expiration time"),
            "{exp:?}"
        );
        assert_eq!(
            exp.to_strength.as_deref(),
            Some(&["REQUIRED".to_owned()][..])
        );
        assert_eq!(exp.from.as_deref(), Some(&*format!("{old}#section-2.4")));
        assert_eq!(exp.to.as_deref(), Some(&*format!("{new}#section-2.4")));
        // Every other claim changed only the date of its Core reference,
        // which was in the reference's tooltip: the text no longer holds
        // it, so they are the same.
        assert!(d.reworded.is_empty(), "{:#?}", d.reworded);
    }

    #[test]
    fn backchannel_logout_response_has_no_normative_change() {
        // §2.8's one change between the versions is "occured" → "occurred".
        let d = backchannel_diff("2.8");
        assert!(d.changes.is_empty(), "{:#?}", d.changes);
        assert_eq!(d.total, 0);
        assert_eq!(d.reworded.len(), 1, "{:#?}", d.reworded);
    }

    #[test]
    fn backchannel_logout_validation_adds_exp_to_a_step() {
        let d = backchannel_diff("2.6");
        assert_eq!(d.changes.len(), 1, "{:#?}", d.changes);
        let step = &d.changes[0];
        assert_eq!(step.change, "changed");
        assert!(step.to.as_deref().unwrap().ends_with("#section-2.6/step-4"));
        assert!(
            step.to_text
                .as_deref()
                .unwrap()
                .contains("iat, and exp Claims")
        );
    }

    /// Each stored freshness record as (source name, the snapshot read back).
    fn freshness(corpus: &Corpus) -> Vec<(String, Snapshot)> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare(
                "SELECT s.name, f.head, f.files, f.dirs, f.untracked, f.git_state
                 FROM source_freshness f JOIN source s ON s.id = f.source_id
                 ORDER BY s.name",
            )
            .unwrap();
        stmt.query_map([], |row| {
            let (files, dirs, untracked): (Vec<u8>, Vec<u8>, Vec<u8>) =
                (row.get(2)?, row.get(3)?, row.get(4)?);
            let snapshot = Snapshot::decode(
                &corpus.path(),
                row.get(1)?,
                &files,
                &dirs,
                &untracked,
                row.get(5)?,
            )
            .unwrap();
            Ok((row.get(0)?, snapshot))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    /// Each stored quick freshness record, as a query reads it back.
    fn quick_records(corpus: &Corpus) -> Vec<Quick> {
        let conn = corpus.sql();
        let mut stmt = conn
            .prepare("SELECT value FROM meta WHERE key LIKE 'local_freshness:%' ORDER BY key")
            .unwrap();
        stmt.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|record| Quick::decode(&record.unwrap()).unwrap())
            .collect()
    }

    #[test]
    fn an_index_run_records_a_snapshot_of_each_local_source_only() {
        let (repo, _server, _rules, mut manifest) = every_kind();
        let other = fixture();
        let remote = Remote::new();
        let commit = other.push(&remote, "main");
        manifest.sources.push(git(&remote, &commit));
        let corpus = Corpus::new();
        corpus.index(&manifest);

        let records = freshness(&corpus);
        assert_eq!(records.len(), 1, "{records:?}");
        let (name, snapshot) = &records[0];
        assert_eq!(name, "app");
        let root = repo.path().canonicalize().unwrap();
        assert_eq!(
            snapshot.head,
            codecite_core::freshness::head(&root).unwrap()
        );
        let paths: Vec<&str> = snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["README.md", "notes.txt", "src/lib.rs"]);
        // Nothing changed since the run.
        assert_eq!(snapshot.check(&root).unwrap(), None);
        // The record a query checks is there too, for the same source only.
        let quick = quick_records(&corpus);
        assert_eq!(quick.len(), 1, "{quick:?}");
        assert_eq!(quick[0].head, snapshot.head);
        assert_eq!(quick[0].index_digest.len(), 64);
        assert_eq!(quick[0].check(&root).unwrap(), None);
        let store = Store::open_read_only(&corpus.path()).unwrap();
        assert!(!store.full_staleness().unwrap().stale);
    }

    #[test]
    fn reindexing_replaces_the_record_and_removing_the_source_drops_it() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        let before = freshness(&corpus);

        repo.write("src/lib.rs", "pub fn renamed() {}\n");
        repo.commit_all(&["src/lib.rs"]);
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        let after = freshness(&corpus);
        assert_eq!(after.len(), 1);
        assert_ne!(after[0].1.head, before[0].1.head);
        let root = repo.path().canonicalize().unwrap();
        assert_eq!(after[0].1.check(&root).unwrap(), None);
        let quick = quick_records(&corpus);
        assert_eq!(quick.len(), 1);
        assert_eq!(quick[0].head, after[0].1.head);

        corpus.index_skipping(
            &manifest(vec![local(&repo, Some("app"))]),
            &[("local", "app")],
        );
        assert!(freshness(&corpus).is_empty());
        assert!(quick_records(&corpus).is_empty());
    }

    #[test]
    fn a_local_source_that_becomes_a_git_source_loses_its_record() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        assert_eq!(freshness(&corpus).len(), 1);

        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        let mut git = git(&remote, &commit);
        if let Source::Git(g) = &mut git {
            g.name = Some("app".into());
        }
        corpus.index(&manifest(vec![git]));
        assert!(freshness(&corpus).is_empty());
        assert!(quick_records(&corpus).is_empty());
    }

    /// An embedder that needs no model: a text's vector is its length and
    /// first byte, and the size of every batch it is given is recorded.
    #[derive(Default)]
    struct Stub {
        batches: std::cell::RefCell<Vec<usize>>,
        /// Return one vector too few, as a broken model might.
        short: bool,
    }

    impl Embed for Stub {
        fn model_id(&self) -> &str {
            "stub@0"
        }

        fn embed(&self, texts: &[&str]) -> codecite_core::Result<Vec<Vec<i8>>> {
            self.batches.borrow_mut().push(texts.len());
            let mut vectors: Vec<Vec<i8>> = texts
                .iter()
                .map(|t| vec![t.len() as i8, t.bytes().next().unwrap_or(0) as i8])
                .collect();
            if self.short {
                vectors.pop();
            }
            Ok(vectors)
        }
    }

    impl Corpus {
        /// Indexes `manifest`, then runs the embedding step with
        /// `embedder` on the same store, as `codecite index` does.
        fn index_embedding(
            &self,
            manifest: &Manifest,
            embedder: Option<&dyn Embed>,
        ) -> IndexSummary {
            let mut summary = self.index(manifest);
            let mut store = Store::open_read_write(&self.path()).unwrap();
            let switch = match embedder {
                Some(model) => Switch::On(model, Retrieval::Hybrid),
                None => Switch::Off,
            };
            summary.embeddings = embed_chunks(&mut store, switch).unwrap();
            summary
        }

        fn embedding_rows(&self) -> usize {
            self.sql()
                .query_row("SELECT count(*) FROM embedding", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap() as usize
        }

        fn chunk_count(&self) -> usize {
            self.chunk_ids().values().map(Vec::len).sum()
        }
    }

    #[test]
    fn the_field_defaults_off_and_indexing_matches_main() {
        assert_eq!(
            Manifest::parse("name = \"test\"\n").unwrap().retrieval,
            Retrieval::Bm25
        );
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        // `index_corpus` alone is the run as it was before the switch.
        let before = Corpus::new();
        before.index(&m);
        let off = Corpus::new();
        let summary = off.index_embedding(&m, None);

        assert_eq!(off.embedding_rows(), 0);
        assert_eq!(off.contents(), before.contents());
        for text in ["validate token", "refresh sessions", "app"] {
            assert_eq!(off.search(text), before.search(text), "{text}");
        }
        assert_eq!(summary.embeddings, Embeddings::default());
        assert!(!summary.to_string().contains("embed"), "{summary}");
    }

    #[test]
    fn the_report_counts_embedded_and_reused() {
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        let corpus = Corpus::new();
        let stub = Stub::default();
        let first = corpus.index_embedding(&m, Some(&stub));
        let chunks = corpus.chunk_count();
        assert!(first.embeddings.on);
        assert_eq!(first.embeddings.embedded, chunks, "{first}");
        assert_eq!(first.embeddings.reused, 0);
        assert_eq!(corpus.embedding_rows(), chunks);
        let report = first.to_string();
        assert!(
            report.contains(&format!(
                "embeddings: embedded {chunks}, reused 0, embedding "
            )),
            "{report}"
        );

        repo.write("notes.txt", "refresh sessions hourly\n");
        repo.commit_all(&["notes.txt"]);
        let second = corpus.index_embedding(&m, Some(&stub));
        assert_eq!(second.embeddings.embedded, 1, "{second}");
        assert_eq!(second.embeddings.reused, chunks - 1);
        // The old text of notes.txt has no chunk now.
        assert_eq!(second.embeddings.removed, 1);
        assert_eq!(corpus.embedding_rows(), chunks);
        let report = second.to_string();
        assert!(
            report.contains(&format!("embedded 1, reused {}, embedding ", chunks - 1)),
            "{report}"
        );
        assert!(report.contains(", removed 1"), "{report}");
    }

    /// How many current chunks have no stored embed hash, and how many
    /// have one other than their embed text's.
    fn hash_gaps(corpus: &Corpus) -> (usize, usize) {
        let store = Store::open_read_only(&corpus.path()).unwrap();
        let sql = corpus.sql();
        let mut missing = 0;
        let mut wrong = 0;
        for (id, hash, _) in store.chunks_to_embed().unwrap() {
            let stored: Option<Vec<u8>> = sql
                .query_row(
                    "SELECT embed_sha256 FROM chunk WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap();
            match stored {
                None => missing += 1,
                Some(s) if s != hash => wrong += 1,
                Some(_) => {}
            }
        }
        (missing, wrong)
    }

    #[test]
    fn an_embedding_run_stores_each_chunks_embed_hash() {
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        let corpus = Corpus::new();
        corpus.index_embedding(&m, None);
        assert_eq!(
            hash_gaps(&corpus),
            (corpus.chunk_count(), 0),
            "off fills nothing"
        );

        let stub = Stub::default();
        corpus.index_embedding(&m, Some(&stub));
        assert_eq!(hash_gaps(&corpus), (0, 0));
        // A corpus embedded before the column existed: the next run fills
        // it, though every text already has its vector.
        corpus
            .sql()
            .execute("UPDATE chunk SET embed_sha256 = NULL", [])
            .unwrap();
        let again = corpus.index_embedding(&m, Some(&stub));
        assert_eq!(again.embeddings.embedded, 0, "{again}");
        assert_eq!(hash_gaps(&corpus), (0, 0));
    }

    #[test]
    fn a_second_index_embeds_nothing() {
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        let corpus = Corpus::new();
        let stub = Stub::default();
        corpus.index_embedding(&m, Some(&stub));
        let calls = stub.batches.borrow().len();

        let second = corpus.index_embedding(&m, Some(&stub));
        assert_eq!(second.embeddings.embedded, 0);
        assert_eq!(second.embeddings.reused, corpus.chunk_count());
        assert_eq!(stub.batches.borrow().len(), calls, "the model ran again");
        assert!(second.to_string().contains("embedded 0, "), "{second}");
    }

    #[test]
    fn chunks_are_embedded_in_bounded_slices() {
        let repo = Repo::new();
        let code: String = (0..EMBED_SLICE + 5)
            .map(|i| format!("pub fn f{i}() {{}}\n\n"))
            .collect();
        repo.write("src/lib.rs", code);
        repo.commit_all(&["src/lib.rs"]);
        let corpus = Corpus::new();
        let stub = Stub::default();
        let summary = corpus.index_embedding(&manifest(vec![local(&repo, None)]), Some(&stub));

        assert_eq!(summary.embeddings.embedded, corpus.chunk_count());
        let batches = stub.batches.borrow();
        assert!(batches.len() >= 2, "{batches:?}");
        assert!(batches.iter().all(|&n| n <= EMBED_SLICE), "{batches:?}");
    }

    #[test]
    fn a_run_with_the_switch_off_keeps_current_vectors_and_drops_stale_ones() {
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        let corpus = Corpus::new();
        corpus.index_embedding(&m, Some(&Stub::default()));
        let chunks = corpus.chunk_count();

        repo.write("notes.txt", "refresh sessions hourly\n");
        repo.commit_all(&["notes.txt"]);
        let off = corpus.index_embedding(&m, None);
        assert!(!off.embeddings.on);
        assert_eq!(off.embeddings.embedded, 0);
        assert_eq!(off.embeddings.removed, 1);
        // Every vector left is keyed by a chunk's current text.
        assert_eq!(corpus.embedding_rows(), chunks - 1);
        let report = off.to_string();
        assert!(
            report.contains("embeddings: removed 1 that no current chunk has"),
            "{report}"
        );
        assert!(!report.contains("embedded"), "{report}");
    }

    #[test]
    fn a_model_that_returns_too_few_vectors_fails_the_step() {
        let repo = fixture();
        let corpus = Corpus::new();
        corpus.index(&manifest(vec![local(&repo, Some("app"))]));
        let stub = Stub {
            short: true,
            ..Stub::default()
        };
        let mut store = Store::open_read_write(&corpus.path()).unwrap();
        let err = embed_chunks(&mut store, Switch::On(&stub, Retrieval::Hybrid)).unwrap_err();
        assert!(
            error_chain(&err).contains("vectors for"),
            "{}",
            error_chain(&err)
        );
        assert_eq!(corpus.embedding_rows(), 0);
    }

    #[test]
    fn the_corpus_records_the_model_and_the_mode() {
        let repo = fixture();
        let m = manifest(vec![local(&repo, Some("app"))]);
        let corpus = Corpus::new();
        let recorded = |corpus: &Corpus| {
            let store = Store::open_read_only(&corpus.path()).unwrap();
            (
                store.embeddings_model().unwrap(),
                store.retrieval().unwrap(),
            )
        };
        corpus.index_embedding(&m, Some(&Stub::default()));
        assert_eq!(
            recorded(&corpus),
            (Some("stub@0".to_owned()), Retrieval::Hybrid)
        );
        let rows = corpus.embedding_rows();

        // `dense` records its mode, and reuses every vector.
        corpus.index(&m);
        let mut store = Store::open_read_write(&corpus.path()).unwrap();
        let dense =
            embed_chunks(&mut store, Switch::On(&Stub::default(), Retrieval::Dense)).unwrap();
        drop(store);
        assert_eq!(dense.embedded, 0);
        assert_eq!(
            recorded(&corpus),
            (Some("stub@0".to_owned()), Retrieval::Dense)
        );

        // `bm25` removes the model and records its mode, and keeps the vectors.
        corpus.index_embedding(&m, None);
        assert_eq!(recorded(&corpus), (None, Retrieval::Bm25));
        assert_eq!(corpus.embedding_rows(), rows);
    }
}
