//! Whether a local checkout changed since the index run read it.
//!
//! There are two checks, and an index run records what each needs before
//! it walks the files ([`Taken::take`]), so an edit during the run makes
//! the source stale, never fresh.
//!
//! # The quick check, for queries
//!
//! A query only asks whether the checkout moved, without visiting its
//! files ([`Quick::check`]): HEAD against the indexed commit, read from
//! `.git` in process ([`head`]), and git's index file for staged changes.
//! It sees exactly two things: HEAD naming another commit (a commit, a
//! checkout, a merge, a pull, a rebase, a reset to another commit), and
//! git's index staging other content (`git add`, `git rm`, an unstaging
//! `git reset`, and a stash or `git reset --hard` of changes that were
//! staged).
//!
//! It does not see the work tree. An edit that isn't staged, a new
//! untracked file and a file deleted without `git rm` are missed. So is
//! taking such changes away again: a checkout indexed with unstaged edits
//! and then stashed, or put back with `git restore`, `git checkout --
//! <file>` or `git reset --hard`, stages what it staged before, and reads
//! as fresh though the index holds the edits. `codecite index` and
//! `codecite index --if-stale` find all of these.
//!
//! git's index file is judged first by the checksum of its content that
//! git ends the file with ([`index_stat`]). The same checksum means the
//! same bytes, which the file's inode, size and mtime can't promise. Other
//! bytes need not change what is staged: `git status` rewrites the file to
//! refresh the stat data it caches. So when the checksum moved, the check
//! reads the file and compares a digest of what it stages (each
//! entry's path, mode, object id and stage: [`entries_digest`]), which
//! such a refresh leaves alone. That costs one read of the file, and only
//! from the first write after the index run until the next one.
//!
//! The index file is read only as a regular file ([`open_index`]). When
//! the index run could read nothing from it, there is nothing to compare:
//! the check judges HEAD alone and never reports a staged change
//! ([`Quick::judges_index`]), even once the file can be read, until an
//! index run reads it.
//!
//! Whatever this check reports, the full check reports too
//! (`Store::full_staleness` runs both), so `codecite index --if-stale`
//! indexes and the warning clears.
//!
//! # The full check, for `codecite index --if-stale`
//!
//! [`Snapshot`] holds HEAD's commit, the size and mtime of every file git
//! lists (tracked, plus untracked files git doesn't ignore; a submodule's
//! directory is left out), the mtime of every directory git doesn't ignore
//! (an empty one and one holding only ignored files included, a nested
//! repository's left out) and of every directory holding a listed file,
//! and the untracked list itself. Any change to a listed file counts, even
//! one the manifest's include and exclude globs leave out of the index: the
//! check errs towards "stale". [`Snapshot::check`] stats every file, so no
//! query runs it.
//!
//! Its common path spawns no process: every file is one `lstat`. Only when
//! a directory's mtime moved, which is how a new file shows (and also a
//! build writing ignored files), does it ask git for the untracked list,
//! and the source is stale only if that list grew.
//!
//! Size and mtime alone can't see an edit that keeps a file's size and
//! lands in the same tick of the file system's clock as the snapshot's
//! stat: a few milliseconds on ext4, one or two seconds on HFS+, FAT and
//! some network mounts. So, as git does for its racily clean index
//! entries, a file whose mtime is within [`RACY_NS`] of the snapshot's
//! time also has its content's SHA-256 recorded, and the check compares
//! the content whenever its size and mtime still match; such a directory
//! is recorded with no mtime, which always sends the check to git's
//! untracked list. Directories are statted before git lists the files, and
//! files after, so a file created in between is either listed or moves a
//! directory's mtime past its record.
//!
//! A digest reads only a regular file, opened without following a
//! symlink, and at most [`MAX_DIGEST_BYTES`] of it: a symlink's digest is
//! that of its target's text, as git stores it, so a link to a device, a
//! FIFO or a file outside the tree is never opened, and a larger racy file
//! isn't hashed and counts as changed until the next index run.
//!
//! A change only to what git lists, with no file written (`git add -f`,
//! `git rm --cached`, an edit to `info/exclude`), moves no file or
//! directory. So the snapshot also records the stat of git's index and of
//! `info/exclude`, and when either moved the check compares git's full
//! listing with the snapshot's files.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::SystemTime;

use sha2::{Digest as _, Sha256};

use crate::{Error, Result};

/// A file's size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    /// Its length in bytes.
    pub size: u64,
    /// Its mtime, in nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
}

/// One file git lists in the source, as the snapshot saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStat {
    /// Its path from the source's root, with `/` separators.
    pub path: String,
    /// Its size and mtime, or `None` when it was missing (a tracked file
    /// deleted from the work tree).
    pub stat: Option<Stat>,
    /// The lowercase hex SHA-256 of its content when its mtime was racy,
    /// too close to the snapshot's time to tell a later edit by; `""` when
    /// it couldn't be read. `None` for a file whose stat is enough.
    pub digest: Option<String>,
}

/// A directory the check watches for new files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirStat {
    /// Its path from the source's root; the root itself is `""`.
    pub path: String,
    /// Its mtime in nanoseconds, or `None` when it couldn't be read or was
    /// racy, which makes the check always ask git.
    pub mtime_ns: Option<i64>,
}

/// A racy file larger than this isn't hashed: it counts as changed until
/// the next index run, so neither the run nor the full check reads it
/// whole.
pub const MAX_DIGEST_BYTES: u64 = 8 * 1024 * 1024;

/// The digest recorded for a racy file too large to hash, or one that
/// grew past [`MAX_DIGEST_BYTES`] while it was read: such a file always
/// counts as changed.
pub const UNHASHED: &str = "unhashed";

/// An mtime this close to the snapshot's time, or later, is racy: an edit
/// after the stat could leave it unchanged. Two seconds covers the coarsest
/// common clock, FAT's.
pub const RACY_NS: i64 = 2_000_000_000;

/// What an index run saw of a local checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// HEAD's commit.
    pub head: String,
    /// Every file git lists, sorted by path.
    pub files: Vec<FileStat>,
    /// Every directory git doesn't ignore, outside nested repositories,
    /// and every directory holding one of `files`, sorted by path.
    pub dirs: Vec<DirStat>,
    /// The untracked files git doesn't ignore, sorted.
    pub untracked: Vec<String>,
    /// The stat of git's index and `info/exclude`, as [`Snapshot::check`]
    /// compares it; `""` when it couldn't be read or `info/exclude` was
    /// racy, which makes the check always compare git's listing.
    pub git_state: String,
}

/// The first way a checkout differs from its snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// HEAD is another commit: a commit, a checkout, a reset.
    HeadMoved {
        /// The commit the index run read.
        from: String,
        /// The commit checked out now.
        to: String,
    },
    /// A file's size or mtime differs, or it appeared or vanished; the
    /// first such path in sort order.
    FileChanged {
        /// Its path from the source's root.
        path: String,
    },
    /// git lists an untracked file the index run didn't see.
    UntrackedAdded,
    /// git's index or exclude rules changed which files it lists, with no
    /// file written: `git add -f`, `git rm --cached`, `info/exclude`.
    ListingChanged,
    /// What git's index stages changed: `git add`, `git rm`, an unstaging
    /// `git reset`, a stash of staged changes. A stash or a restore of
    /// changes that were never staged is not one. Only the quick check
    /// reports it.
    IndexChanged,
}

impl Change {
    /// The change as a stable machine-readable word, as JSON's
    /// `stale_reason` kind: `head_moved`, `files_changed`,
    /// `untracked_added`, `listing_changed` or `index_changed`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Change::HeadMoved { .. } => "head_moved",
            Change::FileChanged { .. } => "files_changed",
            Change::UntrackedAdded => "untracked_added",
            Change::ListingChanged => "listing_changed",
            Change::IndexChanged => "index_changed",
        }
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::HeadMoved { from, to } => {
                write!(f, "HEAD moved from {} to {}", short(from), short(to))
            }
            Change::FileChanged { path } => write!(f, "{path} changed"),
            Change::UntrackedAdded => f.write_str("new untracked files"),
            Change::ListingChanged => f.write_str("git's list of files changed"),
            Change::IndexChanged => f.write_str("staged changes differ"),
        }
    }
}

/// The first 12 characters of a commit id, as people quote them.
fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

impl Snapshot {
    /// Takes the snapshot of the checkout at `root`, which must be the top
    /// of a git work tree with a commit.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] when git can't list the files or resolve HEAD, and
    /// [`Error::Io`] when it can't be run.
    pub fn take(root: &Path) -> Result<Snapshot> {
        let head = head(root)?;
        // Directories first, files after git lists them: see the module doc.
        let mut dirs: BTreeMap<String, Option<i64>> = watched_dirs(root)?
            .into_iter()
            .map(|dir| {
                let mtime = dir_mtime(root, &dir);
                (dir, mtime)
            })
            .collect();
        // git's index and exclude rules before the listing too, so a change
        // after it moves them past their record.
        let git_files = git_files(root);
        let (listed, untracked) = listing(root)?;
        let mut files: Vec<FileStat> = listed
            .into_iter()
            .map(|(path, meta)| FileStat {
                path,
                stat: meta.as_ref().and_then(stat_of),
                digest: None,
            })
            .collect();
        // Every ancestor of a listed file too, and always the root: a file
        // git tracks inside an ignored directory, or a checkout of only
        // submodules.
        dirs.entry(String::new())
            .or_insert_with(|| dir_mtime(root, ""));
        for file in &files {
            let mut dir = parent(&file.path);
            while !dirs.contains_key(dir) {
                dirs.insert(dir.to_owned(), dir_mtime(root, dir));
                dir = parent(dir);
            }
        }
        // Racy entries, judged against the time after every stat.
        let taken = now_ns();
        let racy = |mtime: i64| mtime >= taken.saturating_sub(RACY_NS);
        for file in &mut files {
            if file.stat.is_some_and(|stat| racy(stat.mtime_ns)) {
                file.digest = Some(digest(&root.join(&file.path)));
            }
        }
        let dirs = dirs
            .into_iter()
            .map(|(path, mtime_ns)| DirStat {
                path,
                mtime_ns: mtime_ns.filter(|&mtime| !racy(mtime)),
            })
            .collect();
        let git_state = match git_files {
            Some(git_files) if !git_files.racy(racy) => git_files.text,
            _ => String::new(),
        };
        Ok(Snapshot {
            head,
            files,
            dirs,
            untracked,
            git_state,
        })
    }

    /// The first way the checkout at `root` differs from the snapshot, in
    /// the order HEAD, files, untracked files, git's listing; `None` when
    /// it doesn't.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] when git can't resolve HEAD or list the untracked
    /// files, and [`Error::Io`] when it can't be run.
    pub fn check(&self, root: &Path) -> Result<Option<Change>> {
        let now = head(root)?;
        if now != self.head {
            return Ok(Some(Change::HeadMoved {
                from: self.head.clone(),
                to: now,
            }));
        }
        if let Some(file) = first_changed(root, &self.files) {
            return Ok(Some(Change::FileChanged {
                path: file.path.clone(),
            }));
        }
        let dir_moved = self
            .dirs
            .iter()
            .any(|dir| dir_mtime(root, &dir.path) != dir.mtime_ns);
        if dir_moved && git_paths(root, &["--others"])? != self.untracked {
            return Ok(Some(Change::UntrackedAdded));
        }
        let git_moved = self.git_state.is_empty()
            || git_files(root).is_none_or(|now| now.text != self.git_state);
        if git_moved {
            let (listed, _) = listing(root)?;
            if !listed
                .iter()
                .map(|(path, _)| path)
                .eq(self.files.iter().map(|file| &file.path))
            {
                return Ok(Some(Change::ListingChanged));
            }
        }
        Ok(None)
    }

    /// The files as stored: `path NUL size NUL mtime_ns NUL digest NUL`
    /// per file, with `-` for both numbers when the file was missing and
    /// for the digest when it has none.
    #[must_use]
    pub fn files_blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        for file in &self.files {
            push(&mut blob, &file.path);
            match file.stat {
                Some(stat) => {
                    push(&mut blob, &stat.size.to_string());
                    push(&mut blob, &stat.mtime_ns.to_string());
                }
                None => {
                    push(&mut blob, "-");
                    push(&mut blob, "-");
                }
            }
            push(&mut blob, file.digest.as_deref().unwrap_or("-"));
        }
        blob
    }

    /// The directories as stored: `path NUL mtime_ns NUL` per directory,
    /// `-` for an mtime that couldn't be read.
    #[must_use]
    pub fn dirs_blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        for dir in &self.dirs {
            push(&mut blob, &dir.path);
            push(
                &mut blob,
                &dir.mtime_ns.map_or("-".to_owned(), |m| m.to_string()),
            );
        }
        blob
    }

    /// The untracked files as stored: `path NUL` per file.
    #[must_use]
    pub fn untracked_blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        for path in &self.untracked {
            push(&mut blob, path);
        }
        blob
    }

    /// Reads a snapshot back from its stored parts; `corpus` names the file
    /// they came from, for the error.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCorpus`] when a blob isn't in the stored form.
    pub fn decode(
        corpus: &Path,
        head: String,
        files: &[u8],
        dirs: &[u8],
        untracked: &[u8],
        git_state: String,
    ) -> Result<Snapshot> {
        let bad = |what: &str| Error::InvalidCorpus {
            path: corpus.to_owned(),
            reason: format!("malformed source freshness record ({what})"),
        };
        let files = fields(files)
            .ok_or_else(|| bad("files"))?
            .chunks(4)
            .map(|record| {
                let [path, size, mtime, digest] = record else {
                    return None;
                };
                let path = relative(path)?;
                let stat = match (*size, *mtime) {
                    ("-", "-") => None,
                    (size, mtime) => Some(Stat {
                        size: size.parse().ok()?,
                        mtime_ns: mtime.parse().ok()?,
                    }),
                };
                Some(FileStat {
                    path: path.to_owned(),
                    stat,
                    digest: (*digest != "-").then(|| (*digest).to_owned()),
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("files"))?;
        let dirs = fields(dirs)
            .ok_or_else(|| bad("dirs"))?
            .chunks(2)
            .map(|record| match record {
                [path, "-"] => Some(DirStat {
                    path: dir_path(path)?.to_owned(),
                    mtime_ns: None,
                }),
                [path, mtime] => Some(DirStat {
                    path: dir_path(path)?.to_owned(),
                    mtime_ns: Some(mtime.parse().ok()?),
                }),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("dirs"))?;
        let untracked = fields(untracked)
            .ok_or_else(|| bad("untracked"))?
            .into_iter()
            .map(str::to_owned)
            .collect();
        Ok(Snapshot {
            head,
            files,
            dirs,
            untracked,
            git_state,
        })
    }
}

/// What an index run records of a local checkout: both checks' records,
/// taken before the walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// What a query compares.
    pub quick: Quick,
    /// What `codecite index --if-stale` compares.
    pub snapshot: Snapshot,
}

impl Taken {
    /// Takes both records of the checkout at `root`, the quick one first,
    /// so a change while the snapshot is taken moves the checkout past it.
    ///
    /// # Errors
    ///
    /// As [`Snapshot::take`].
    pub fn take(root: &Path) -> Result<Taken> {
        let quick = Quick::take(root)?;
        let snapshot = Snapshot::take(root)?;
        Ok(Taken { quick, snapshot })
    }
}

/// What a query compares with a local checkout: HEAD and git's index,
/// never the files. See the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quick {
    /// HEAD's commit.
    pub head: String,
    /// The size and checksum of git's index file ([`index_stat`]); `""`
    /// when nothing can prove the file unchanged, which sends every check
    /// to the digest.
    pub index_stat: String,
    /// The digest of what git's index stages ([`entries_digest`]); `""`
    /// when the file couldn't be read as one, so any move of its stat
    /// counts as a change. With no stat either, the index isn't judged
    /// ([`Quick::judges_index`]).
    pub index_digest: String,
}

/// The version [`Quick::encode`] writes first, so a later form is told
/// from this one.
const QUICK_VERSION: &str = "1";

impl Quick {
    /// Takes the record of the checkout at `root`, which must be the top
    /// of a git work tree with a commit.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] when git can't resolve HEAD, and [`Error::Io`] when
    /// it can't be run.
    pub fn take(root: &Path) -> Result<Quick> {
        let head = head(root)?;
        // The stat before the read: a write in between moves the file past
        // its recorded stat, and the next check compares the digests.
        let (index_stat, index_digest) = match index_gitdir(root) {
            Some(gitdir) => (
                index_stat(&gitdir, head.len() / 2),
                index_digest(&gitdir, &head).unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        Ok(Quick {
            head,
            index_stat,
            index_digest,
        })
    }

    /// Whether the checkout at `root` moved since the record was taken:
    /// HEAD first, then what git's index stages. `None` when neither did.
    /// It reads `.git` only, and never the work tree's files.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] when git can't resolve HEAD, and [`Error::Io`] when
    /// it can't be run.
    pub fn check(&self, root: &Path) -> Result<Option<Change>> {
        let now = head(root)?;
        if now != self.head {
            return Ok(Some(Change::HeadMoved {
                from: self.head.clone(),
                to: now,
            }));
        }
        // Nothing to compare the index with, even if it can be read now.
        if !self.judges_index() {
            return Ok(None);
        }
        let gitdir = index_gitdir(root);
        if !self.index_stat.is_empty()
            && gitdir
                .as_deref()
                .is_some_and(|gitdir| index_stat(gitdir, now.len() / 2) == self.index_stat)
        {
            return Ok(None);
        }
        // The file was written since, or its stat proves nothing: a write
        // that only refreshed git's cached stat data stages the same.
        // No digest now means the file moved since the record was taken.
        let same = gitdir
            .and_then(|gitdir| index_digest(&gitdir, &now))
            .is_some_and(|digest| digest == self.index_digest);
        Ok((!same).then_some(Change::IndexChanged))
    }

    /// Whether the record can tell if git's index moved. It can't when
    /// the index run could read neither a checksum nor a digest from it:
    /// the file isn't a regular file, can't be opened, or is a split index
    /// with no checksum that git had just written. [`Quick::check`] then
    /// judges HEAD alone and never reports a staged change, since a
    /// warning no index run could clear is worse than none. That holds
    /// even if the file can be read by then (git's next write puts a
    /// regular file where a symlink was): the record has nothing to
    /// compare it with, and the next index run's will.
    #[must_use]
    pub fn judges_index(&self) -> bool {
        !(self.index_stat.is_empty() && self.index_digest.is_empty())
    }

    /// The record as stored: the version, HEAD, the index's stat and its
    /// digest, separated by tabs.
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "{QUICK_VERSION}\t{}\t{}\t{}",
            self.head, self.index_stat, self.index_digest
        )
    }

    /// Reads a stored record back; `None` when it isn't in the stored
    /// form, or is in a later one.
    #[must_use]
    pub fn decode(text: &str) -> Option<Quick> {
        let mut fields = text.split('\t');
        let (version, head, index_stat, index_digest) = (
            fields.next()?,
            fields.next()?,
            fields.next()?,
            fields.next()?,
        );
        (version == QUICK_VERSION && fields.next().is_none() && is_object_id(head)).then(|| Quick {
            head: head.to_owned(),
            index_stat: index_stat.to_owned(),
            index_digest: index_digest.to_owned(),
        })
    }
}

/// What tells one content of git's index file in `gitdir` from another,
/// for a repository whose object ids are `oid_len` bytes: the file's size
/// and the checksum of its whole content, which git writes as its last
/// `oid_len` bytes. `-` when there is no file.
///
/// The checksum is what proves the file unchanged: it covers every byte,
/// so the same one means the same content. The file's inode, size and
/// mtime can't promise that. Staging an edit keeps the size, a file system
/// hands a freed inode to a later file, and two writes can land in one
/// tick of its clock. Nor do they move only when the content does: git
/// often writes the same bytes to a new file, which the checksum sees
/// through. It costs one read of those bytes.
///
/// git leaves the checksum zero under `index.skipHash`. Then the inode,
/// size and mtime are all there is, and a file written within [`RACY_NS`]
/// of now gives `""`, on every platform: a later write in the same tick
/// could bring the same stat back, so every check of such a record
/// compares the digest. So does a file too short to hold a checksum or
/// one that can't be read.
fn index_stat(gitdir: &Path, oid_len: usize) -> String {
    use std::io::{Seek as _, SeekFrom};

    if oid_len == 0 {
        return String::new();
    }
    let (mut file, meta) = match open_index(gitdir) {
        Opened::File(file, meta) => (file, meta),
        Opened::Missing => return "-".to_owned(),
        Opened::Unreadable => return String::new(),
    };
    let mut checksum = vec![0; oid_len];
    let read = u64::try_from(oid_len)
        .ok()
        .and_then(|len| meta.len().checked_sub(len))
        .is_some_and(|at| {
            file.seek(SeekFrom::Start(at)).is_ok() && file.read_exact(&mut checksum).is_ok()
        });
    if !read {
        return String::new();
    }
    if checksum.iter().any(|&b| b != 0) {
        return format!("{} {}", meta.len(), hex(&checksum));
    }
    match mtime_ns(&meta) {
        Some(mtime) if mtime < now_ns().saturating_sub(RACY_NS) => {
            format!("{} {} {mtime} -", inode(&meta), meta.len())
        }
        _ => String::new(),
    }
}

/// git's index file in a git directory, as [`open_index`] found it.
enum Opened {
    /// A regular file, open for reading, with its own metadata.
    File(fs::File, fs::Metadata),
    /// No file: a repository with nothing ever staged.
    Missing,
    /// Something that isn't a regular file, or one that can't be opened.
    Unreadable,
}

/// Opens git's index file in `gitdir`, once, for everything that reads it.
///
/// Only a regular file is read. A symlink, a FIFO and a device are
/// [`Opened::Unreadable`]: a query must not block on one or read one
/// without end. On Unix the open itself refuses a symlink and never waits
/// for a FIFO's writer; the metadata is the opened file's own, so what was
/// judged is what is read.
fn open_index(gitdir: &Path) -> Opened {
    let path = gitdir.join("index");
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    // Elsewhere there is no such open: the path is judged first.
    #[cfg(not(unix))]
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Opened::Unreadable,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Opened::Missing,
        Err(_) => return Opened::Unreadable,
    }
    match options.open(&path) {
        Ok(file) => match file.metadata() {
            Ok(meta) if meta.is_file() => Opened::File(file, meta),
            _ => Opened::Unreadable,
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Opened::Missing,
        Err(_) => Opened::Unreadable,
    }
}

/// An index file larger than this isn't read for its digest, so a query
/// never holds more than this of it in memory: any write to it counts as
/// a change. git's own index for the Linux kernel is about 10 MiB.
const MAX_INDEX_BYTES: u64 = 512 * 1024 * 1024;

/// The digest of what the index file in `gitdir` stages, for a repository
/// whose HEAD is `head` (its length gives the object ids' length). `None`
/// when the file is missing, too large or not one [`entries_digest`]
/// reads: [`open_index`] says what is read at all.
fn index_digest(gitdir: &Path, head: &str) -> Option<String> {
    let Opened::File(file, meta) = open_index(gitdir) else {
        return None;
    };
    if meta.len() > MAX_INDEX_BYTES {
        return None;
    }
    // The cap holds for what is read, not only for the size the file had
    // when it was opened: a file that grows meanwhile is cut off and
    // refused.
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).ok()?);
    file.take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).ok()? > MAX_INDEX_BYTES {
        return None;
    }
    entries_digest(&bytes, head.len() / 2)
}

/// The lowercase hex SHA-256 of what a git index file stages: each
/// entry's mode, object id, stage, intent-to-add and skip-worktree flags
/// and path, in the file's order. The stat data git caches beside each
/// entry is left out, so a refresh of it (`git status`) gives the same
/// digest, and any staged change gives another.
///
/// Reads index versions 2, 3 and 4 with object ids of `oid_len` bytes.
/// `None` for anything else: another version, a file cut short, or a split
/// index (a `link` extension), whose entries live in a second file.
fn entries_digest(bytes: &[u8], oid_len: usize) -> Option<String> {
    entries_digest_counted(bytes, oid_len).map(|(digest, _)| digest)
}

/// [`entries_digest`], and how many bytes it hashed.
///
/// A path goes into the digest as the length of the longest prefix it
/// shares with the path before it, then the bytes after that prefix. That
/// is the same for the same paths whichever version wrote them, and it
/// never hashes a shared prefix twice: version 4 stores each path as a
/// change to the one before, so a crafted file whose every entry adds one
/// byte to an ever longer path would otherwise cost the square of its
/// size. The bytes hashed are at most the file's own plus a few per entry.
fn entries_digest_counted(bytes: &[u8], oid_len: usize) -> Option<(String, usize)> {
    /// The stat fields before the object id: ten 32-bit numbers, the mode
    /// the seventh.
    const STAT_LEN: usize = 40;
    const MODE_AT: usize = 24;
    /// In an entry's flags: it has a second, extended flags field.
    const EXTENDED: u16 = 0x4000;
    /// In an entry's flags: the merge stage.
    const STAGE: u16 = 0x3000;
    /// In the extended flags: skip-worktree and intent-to-add.
    const KEPT_EXTENDED: u16 = 0x6000;

    let u32_at = |at: usize| {
        let bytes: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    };
    let u16_at = |at: usize| {
        let bytes: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(u16::from_be_bytes(bytes))
    };
    if bytes.get(..4)? != b"DIRC" {
        return None;
    }
    let version = u32_at(4)?;
    if !(2..=4).contains(&version) {
        return None;
    }
    let count = u32_at(8)?;
    // The file ends with a checksum the length of an object id.
    let end = bytes.len().checked_sub(oid_len)?;
    let mut hasher = Sha256::new();
    let mut hashed = 0;
    let mut feed = |part: &[u8]| {
        hasher.update(part);
        hashed += part.len();
    };
    let mut path: Vec<u8> = Vec::new();
    let mut at: usize = 12;
    for _ in 0..count {
        let start = at;
        let oid_at = start.checked_add(STAT_LEN)?;
        let flags_at = oid_at.checked_add(oid_len)?;
        let flags = u16_at(flags_at)?;
        at = flags_at + 2;
        let mut extended = 0;
        if flags & EXTENDED != 0 {
            if version < 3 {
                return None;
            }
            extended = u16_at(at)?;
            at += 2;
        }
        // How much of the path before this entry's keeps: in version 4,
        // all but the `strip` bytes the entry drops; else none, and the
        // entry holds its whole path.
        let keep = if version == 4 {
            let (strip, used) = varint(bytes.get(at..end)?)?;
            at += used;
            path.len().checked_sub(strip)?
        } else {
            0
        };
        // The bytes up to a NUL follow what it keeps.
        let rest = bytes.get(at..end)?;
        let len = rest.iter().position(|&b| b == 0)?;
        let added = &rest[..len];
        // The longest prefix shared with the path before, however much of
        // it the file itself shared: at most `len` bytes are compared.
        let shared = path[keep..]
            .iter()
            .zip(added)
            .take_while(|(before, now)| before == now)
            .count();
        path.truncate(keep);
        path.extend_from_slice(added);
        at += len;
        if version == 4 {
            at += 1;
        } else {
            // One to eight NULs pad the entry to a multiple of eight bytes.
            at = start + ((at - start + 8) & !7);
        }
        if at > end {
            return None;
        }
        feed(&bytes[start + MODE_AT..start + MODE_AT + 4]);
        feed(&bytes[oid_at..flags_at]);
        feed(&(flags & STAGE).to_be_bytes());
        feed(&(extended & KEPT_EXTENDED).to_be_bytes());
        feed(&u64::try_from(keep + shared).ok()?.to_be_bytes());
        feed(&added[shared..]);
        feed(&[0]);
    }
    // The extensions: a four-byte name and a length each.
    while at < end {
        if bytes.get(at..at.checked_add(4)?)? == b"link" {
            return None;
        }
        let len = usize::try_from(u32_at(at + 4)?).ok()?;
        at = at.checked_add(8)?.checked_add(len)?;
    }
    (at == end).then(|| (hex(hasher.finalize().as_slice()), hashed))
}

/// A number in the variable-length form index version 4 writes before a
/// path, and how many bytes it took.
fn varint(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut used = 0;
    let mut byte = *bytes.get(used)?;
    used += 1;
    let mut value = usize::from(byte & 0x7f);
    while byte & 0x80 != 0 {
        byte = *bytes.get(used)?;
        used += 1;
        value = value
            .checked_add(1)?
            .checked_mul(128)?
            .checked_add(usize::from(byte & 0x7f))?;
    }
    Some((value, used))
}

/// `path` when it is a relative path that stays inside the root: no
/// leading `/`, no `.` or `..` and no empty part. A stored record is the
/// only source of these paths, so anything else is malformed.
fn relative(path: &str) -> Option<&str> {
    (!path.is_empty()
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".."))
    .then_some(path)
}

/// A directory's path as [`relative`] allows it, or `""`, the root.
fn dir_path(path: &str) -> Option<&str> {
    if path.is_empty() {
        Some(path)
    } else {
        relative(path)
    }
}

/// Each thread stats at least this many files: starting a thread costs
/// about as much as statting a few dozen, so a small checkout gets few.
const PER_THREAD: usize = 256;

/// At most this many threads stat a checkout's files.
const MAX_THREADS: usize = 16;

/// The first of `files`, in their order, whose size or mtime differs from
/// the snapshot's. The files are split into one contiguous run per
/// thread, each thread finds its run's first change, and the earliest
/// run's wins, so the answer is the one a single thread would give. The
/// check runs beside a query that answers in a few milliseconds, so it is
/// spread even over a few hundred files.
fn first_changed<'a>(root: &Path, files: &'a [FileStat]) -> Option<&'a FileStat> {
    let changed = |file: &&FileStat| {
        let path = root.join(&file.path);
        stat(&path) != file.stat
            || file
                .digest
                .as_ref()
                .is_some_and(|recorded| recorded == UNHASHED || digest(&path) != *recorded)
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_THREADS)
        .min(files.len().div_ceil(PER_THREAD));
    if threads < 2 {
        return files.iter().find(changed);
    }
    let run = files.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let runs: Vec<_> = files
            .chunks(run)
            .map(|run| scope.spawn(move || run.iter().find(changed)))
            .collect();
        runs.into_iter()
            .map(|run| {
                run.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .find_map(|found| found)
    })
}

/// Appends `field` and its NUL terminator.
fn push(blob: &mut Vec<u8>, field: &str) {
    blob.extend_from_slice(field.as_bytes());
    blob.push(0);
}

/// Splits a blob of NUL-terminated UTF-8 fields; `None` when it isn't one.
fn fields(blob: &[u8]) -> Option<Vec<&str>> {
    if blob.is_empty() {
        return Some(Vec::new());
    }
    let body = blob.strip_suffix(&[0])?;
    body.split(|&b| b == 0)
        .map(|field| std::str::from_utf8(field).ok())
        .collect()
}

/// The directory part of a `/`-separated path; `""` for the root.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `path`'s own size and mtime, not a symlink's target's; `None` when it
/// can't be read.
fn stat(path: &Path) -> Option<Stat> {
    #[cfg(test)]
    tests::visit();
    stat_of(&fs::symlink_metadata(path).ok()?)
}

/// The size and mtime `meta` holds.
fn stat_of(meta: &fs::Metadata) -> Option<Stat> {
    Some(Stat {
        size: meta.len(),
        mtime_ns: mtime_ns(meta)?,
    })
}

/// The lowercase hex SHA-256 of what `path` holds, judged by its own
/// file type, never a symlink's target's: a regular file's content, read
/// through [`open_regular`]; a symlink's target text, as git stores it;
/// [`UNHASHED`] for a regular file over [`MAX_DIGEST_BYTES`]; `""` for any
/// other type (a FIFO, socket or device, which has no content to read) and
/// when it can't be read.
fn digest(path: &Path) -> String {
    #[cfg(test)]
    tests::visit();
    let Ok(meta) = fs::symlink_metadata(path) else {
        return String::new();
    };
    let kind = meta.file_type();
    if kind.is_symlink() {
        return fs::read_link(path).map_or_else(
            |_| String::new(),
            |target| hex(Sha256::digest(target.as_os_str().as_encoded_bytes()).as_slice()),
        );
    }
    if !kind.is_file() {
        return String::new();
    }
    if meta.len() > MAX_DIGEST_BYTES {
        return UNHASHED.to_owned();
    }
    let Ok(file) = open_regular(path) else {
        return String::new();
    };
    // Streamed, and at most one byte past the cap, in case the file grew.
    let mut reader = BufReader::new(file).take(MAX_DIGEST_BYTES + 1);
    let mut hasher = Sha256::new();
    let mut read = 0;
    let mut buf = [0; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                read += u64::try_from(n).unwrap_or(u64::MAX);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return String::new(),
        }
    }
    if read > MAX_DIGEST_BYTES {
        return UNHASHED.to_owned();
    }
    hex(hasher.finalize().as_slice())
}

/// Opens `path` for reading only if it is a regular file. On Unix the
/// open doesn't follow a symlink (`O_NOFOLLOW`) and doesn't wait for a
/// FIFO's writer (`O_NONBLOCK`), so a file swapped for either after the
/// caller's `lstat` fails or is refused here; the opened file's own type
/// is checked again either way.
fn open_regular(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

/// `bytes` in lowercase hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// git's index and `info/exclude` as [`Snapshot::git_state`] records them.
struct GitFiles {
    /// Each one's identity, size and mtime, `-` when it is missing.
    text: String,
    /// `info/exclude`'s mtime, which can be racy. The index's isn't
    /// judged: git renames a new index over the old, which moves its inode.
    exclude_mtime: Option<i64>,
}

impl GitFiles {
    /// Whether `info/exclude` was edited too close to the snapshot's time
    /// for a later edit to move its stat.
    fn racy(&self, racy: impl Fn(i64) -> bool) -> bool {
        self.exclude_mtime.is_some_and(racy)
    }
}

/// The stat of git's index and `info/exclude` in the work tree at `root`,
/// or `None` when its git directory can't be found in process or, where
/// there are no inodes, the index was written within [`RACY_NS`] of now.
fn git_files(root: &Path) -> Option<GitFiles> {
    let gitdir = gitdir(root)?;
    let index = fs::symlink_metadata(gitdir.join("index")).ok();
    let exclude = fs::symlink_metadata(common_dir(&gitdir).join("info/exclude")).ok();
    let line = |meta: &Option<fs::Metadata>| match meta {
        Some(meta) => format!(
            "{} {} {}",
            inode(meta),
            meta.len(),
            mtime_ns(meta).map_or("-".to_owned(), |m| m.to_string())
        ),
        None => "-".to_owned(),
    };
    #[cfg(not(unix))]
    if index
        .as_ref()
        .and_then(mtime_ns)
        .is_some_and(|mtime| mtime >= now_ns().saturating_sub(RACY_NS))
    {
        return None;
    }
    Some(GitFiles {
        text: format!("index {} exclude {}", line(&index), line(&exclude)),
        exclude_mtime: exclude.as_ref().and_then(mtime_ns),
    })
}

#[cfg(unix)]
fn inode(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    meta.ino()
}

#[cfg(not(unix))]
fn inode(_meta: &fs::Metadata) -> u64 {
    0
}

/// Every path git lists, tracked or untracked and not ignored, sorted,
/// with its `lstat` (`None` when it is missing), and the untracked ones on
/// their own, sorted. One listing gives both, so a file created while git
/// runs is in both or neither. A submodule is listed as one path, its
/// directory: left out, so a write inside it, which the index never
/// reads, isn't a change. A path that isn't UTF-8 is left out, as the walk
/// leaves it out of the index.
type Listing = (Vec<(String, Option<fs::Metadata>)>, Vec<String>);

/// See [`Listing`].
fn listing(root: &Path) -> Result<Listing> {
    let mut paths = Vec::new();
    let mut untracked = Vec::new();
    let out = git(
        root,
        &[
            "ls-files",
            "-z",
            "-t",
            "--exclude-standard",
            "--cached",
            "--others",
        ],
    )?;
    for entry in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        // `<tag> <path>`; `?` tags an untracked file.
        let (Some((&tag, rest)), Some(b' ')) = (entry.split_first(), entry.get(1)) else {
            continue;
        };
        let Ok(path) = std::str::from_utf8(&rest[1..]) else {
            continue;
        };
        if tag == b'?' {
            untracked.push(path.to_owned());
        }
        paths.push(path.to_owned());
    }
    paths.sort();
    paths.dedup();
    untracked.sort();
    let listed = paths
        .into_iter()
        .filter_map(|path| {
            let meta = fs::symlink_metadata(root.join(&path)).ok();
            if meta.as_ref().is_some_and(fs::Metadata::is_dir) {
                return None;
            }
            Some((path, meta))
        })
        .collect();
    Ok((listed, untracked))
}

/// Now, in nanoseconds since the Unix epoch.
fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_nanos()).ok())
        .unwrap_or(i64::MAX)
}

/// Every directory under `root` that git doesn't ignore, by path from the
/// root, the root itself as `""`: an empty one and one holding only
/// ignored files included, since a new file in either moves only its mtime.
/// `.git`, an ignored directory and a nested repository (a directory with
/// its own `.git`, such as a checked-out submodule) are not entered.
fn watched_dirs(root: &Path) -> Result<Vec<String>> {
    let ignored = ignored_dirs(root)?;
    let mut found = vec![String::new()];
    let mut stack = vec![String::new()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(if dir.is_empty() {
            root.to_owned()
        } else {
            root.join(&dir)
        }) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name == ".git" {
                continue;
            }
            let path = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            if ignored.contains(&path) || fs::symlink_metadata(entry.path().join(".git")).is_ok() {
                continue;
            }
            found.push(path.clone());
            stack.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// The directories git ignores under `root`. `git ls-files --ignored
/// --directory` also names a directory that only holds ignored files,
/// which isn't itself ignored, so `git check-ignore` confirms each one.
fn ignored_dirs(root: &Path) -> Result<HashSet<String>> {
    let listing = git(
        root,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )?;
    let mut input = Vec::new();
    for entry in listing.split(|&b| b == 0) {
        if let Some(dir) = entry.strip_suffix(b"/") {
            input.extend_from_slice(dir);
            input.push(0);
        }
    }
    if input.is_empty() {
        return Ok(HashSet::new());
    }
    let args = ["check-ignore", "-z", "--stdin"];
    let mut child = crate::git::command(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Written on its own thread, so a full stdout pipe can't deadlock it.
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output()?;
    let written = writer
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    // Exit 1 means none of them is ignored. git's own failure is checked
    // before the write's, which is only a broken pipe when git exits early.
    if !(output.status.success() || output.status.code() == Some(1)) {
        return Err(Error::Git {
            root: root.to_owned(),
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    written?;
    Ok(output
        .stdout
        .split(|&b| b == 0)
        .filter(|dir| !dir.is_empty())
        .filter_map(|dir| String::from_utf8(dir.to_vec()).ok())
        .collect())
}

/// The mtime of the directory `dir` under `root`.
fn dir_mtime(root: &Path, dir: &str) -> Option<i64> {
    #[cfg(test)]
    tests::visit();
    let path = if dir.is_empty() {
        root.to_owned()
    } else {
        root.join(dir)
    };
    mtime_ns(&fs::symlink_metadata(path).ok()?)
}

#[cfg(unix)]
fn mtime_ns(meta: &fs::Metadata) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    meta.mtime()
        .checked_mul(1_000_000_000)?
        .checked_add(meta.mtime_nsec())
}

#[cfg(not(unix))]
fn mtime_ns(meta: &fs::Metadata) -> Option<i64> {
    let since = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    i64::try_from(since.as_nanos()).ok()
}

/// `git ls-files -z --exclude-standard <which>`, sorted. A path that isn't
/// UTF-8 is left out, as the walk leaves it out of the index.
fn git_paths(root: &Path, which: &[&str]) -> Result<Vec<String>> {
    let mut args = vec!["ls-files", "-z", "--exclude-standard"];
    args.extend_from_slice(which);
    let out = git(root, &args)?;
    let mut paths: Vec<String> = out
        .split(|&b| b == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|path| String::from_utf8(path.to_vec()).ok())
        .collect();
    paths.sort();
    Ok(paths)
}

/// Runs a read-only git command through [`crate::git::command`].
fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = crate::git::command(root).args(args).output()?;
    if !output.status.success() {
        return Err(Error::Git {
            root: root.to_owned(),
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(output.stdout)
}

/// HEAD's commit in the checkout at `root`: read from `.git` in process,
/// or from `git rev-parse HEAD` when the layout is one [`head_in_process`]
/// doesn't read.
///
/// # Errors
///
/// [`Error::Git`] when git can't resolve HEAD, and [`Error::Io`] when it
/// can't be run.
pub fn head(root: &Path) -> Result<String> {
    if let Some(head) = head_in_process(root) {
        return Ok(head);
    }
    let out = git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    Ok(String::from_utf8_lossy(&out).trim_end().to_owned())
}

/// HEAD's commit read from the files: `.git` as a directory or as a
/// `gitdir:` file (a linked worktree), its `commondir`, a detached HEAD or
/// `ref: refs/heads/<branch>` resolved as a loose ref or in `packed-refs`.
/// `None` for anything else (reftable, a symbolic ref chain, a file that
/// can't be read), so the caller asks git.
fn head_in_process(root: &Path) -> Option<String> {
    let gitdir = gitdir(root)?;
    let common = common_dir(&gitdir);
    if common.join("reftable").exists() {
        return None;
    }
    let head = fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let head = head.trim_end();
    if is_object_id(head) {
        return Some(head.to_owned());
    }
    let name = head.strip_prefix("ref: ")?;
    if !name.starts_with("refs/heads/") || name.split('/').any(|part| part == "..") {
        return None;
    }
    if let Ok(loose) = fs::read_to_string(common.join(name)) {
        let loose = loose.trim_end();
        return is_object_id(loose).then(|| loose.to_owned());
    }
    let packed = fs::read_to_string(common.join("packed-refs")).ok()?;
    packed
        .lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('^'))
        .find_map(|line| {
            let (id, line_name) = line.split_once(' ')?;
            (line_name == name && is_object_id(id)).then(|| id.to_owned())
        })
}

/// The git directory whose index file the quick check reads: [`gitdir`],
/// or what git says when that can't tell (`git rev-parse
/// --absolute-git-dir`), so a layout read in process and one only git
/// understands are judged alike. `None` only when git has no answer.
fn index_gitdir(root: &Path) -> Option<PathBuf> {
    gitdir(root).or_else(|| {
        let out = git(root, &["rev-parse", "--absolute-git-dir"]).ok()?;
        let path = String::from_utf8(out).ok()?;
        let path = path.trim_end_matches(['\n', '\r']);
        (!path.is_empty()).then(|| PathBuf::from(path))
    })
}

/// The git directory of the work tree at `root`: `.git` itself, as a
/// directory or a symlink to one, or the directory a `.git` file's
/// `gitdir:` line names.
fn gitdir(root: &Path) -> Option<PathBuf> {
    let dotgit = root.join(".git");
    // Followed: a `.git` that is a symlink to a directory is that one.
    let meta = fs::metadata(&dotgit).ok()?;
    if meta.is_dir() {
        return Some(dotgit);
    }
    let text = fs::read_to_string(&dotgit).ok()?;
    let target = text.strip_prefix("gitdir: ")?.trim_end();
    Some(root.join(target))
}

/// The common git directory of `gitdir`: the one its `commondir` file
/// names, for a linked worktree, else `gitdir` itself.
fn common_dir(gitdir: &Path) -> PathBuf {
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(text) => gitdir.join(text.trim_end()),
        Err(_) => gitdir.to_owned(),
    }
}

/// A full SHA-1 or SHA-256 object id in lowercase hex.
fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
#[cfg(test)]
pub(crate) mod tests {
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime};

    use std::process::Command;

    use super::*;

    /// A throwaway git repository with one commit on `main`.
    pub(crate) struct Repo {
        dir: tempfile::TempDir,
    }

    impl Repo {
        pub(crate) fn new() -> Self {
            let repo = Repo {
                dir: tempfile::tempdir().unwrap(),
            };
            repo.git(&["init", "-q", "-b", "main"]);
            repo.write(".gitignore", "*.log\n");
            repo.write("src/a.rs", "fn a() {}\n");
            repo.write("b.md", "# b\n");
            repo.commit();
            repo
        }

        pub(crate) fn root(&self) -> &Path {
            self.dir.path()
        }

        pub(crate) fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .arg("-C")
                .arg(self.root())
                .args(["-c", "user.name=codecite", "-c", "user.email=c@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout)
                .unwrap()
                .trim_end()
                .to_owned()
        }

        pub(crate) fn write(&self, path: &str, contents: &str) {
            let full = self.root().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, contents).unwrap();
        }

        pub(crate) fn commit(&self) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", "test"]);
        }

        /// Moves `path`'s mtime a minute ahead, as a later edit would: a
        /// test runs faster than the file system's clock ticks.
        pub(crate) fn touch(&self, path: &str) {
            let later = SystemTime::now() + Duration::from_secs(60);
            File::open(self.root().join(path))
                .unwrap()
                .set_modified(later)
                .unwrap();
        }
    }

    fn check(repo: &Repo, snapshot: &Snapshot) -> Option<Change> {
        snapshot.check(repo.root()).unwrap()
    }

    thread_local! {
        /// How many files and directories of a work tree this thread
        /// looked at: every `stat`, `digest` and `dir_mtime`.
        static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Counts one look at a file or directory of a work tree.
    pub(super) fn visit() {
        VISITS.with(|visits| visits.set(visits.get() + 1));
    }

    /// How many looks `run` took on this thread.
    fn visits(run: impl FnOnce()) -> usize {
        let before = VISITS.with(std::cell::Cell::get);
        run();
        VISITS.with(std::cell::Cell::get) - before
    }

    fn quick(repo: &Repo, record: &Quick) -> Option<Change> {
        record.check(repo.root()).unwrap()
    }

    /// git's index file in `repo`, as the quick check stats it.
    fn index_stat_of(repo: &Repo) -> String {
        index_stat(&repo.root().join(".git"), 20)
    }

    #[test]
    fn the_quick_check_is_fresh_right_after_take() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(record.head, repo.git(&["rev-parse", "HEAD"]));
        assert!(!record.index_stat.is_empty() && record.index_stat != "-");
        assert_eq!(record.index_digest.len(), 64);
        assert_eq!(quick(&repo, &record), None);
    }

    #[test]
    fn the_quick_check_visits_no_file_of_the_work_tree() {
        let repo = Repo::new();
        // Under `PER_THREAD` files, so the full check stays on this thread
        // and its visits are counted here.
        for n in 0..100 {
            repo.write(&format!("src/f{n}.rs"), "fn f() {}\n");
        }
        repo.commit();
        let taken = Taken::take(repo.root()).unwrap();
        let full = visits(|| assert_eq!(check(&repo, &taken.snapshot), None));
        assert!(full >= 100, "{full}");
        assert_eq!(visits(|| assert_eq!(quick(&repo, &taken.quick), None)), 0);
        // Nor when HEAD moved, nor when the index was written.
        repo.git(&["commit", "-q", "--allow-empty", "-m", "empty"]);
        assert_eq!(visits(|| assert!(quick(&repo, &taken.quick).is_some())), 0);
        let record = Quick::take(repo.root()).unwrap();
        repo.write("src/f0.rs", "fn f() { staged }\n");
        repo.git(&["add", "src/f0.rs"]);
        assert_eq!(visits(|| assert!(quick(&repo, &record).is_some())), 0);
    }

    #[test]
    fn the_quick_check_sees_a_commit_and_a_checkout() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["commit", "-q", "--allow-empty", "-m", "empty"]);
        let change = quick(&repo, &record).unwrap();
        assert_eq!(change.kind(), "head_moved");

        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["checkout", "-q", "-b", "other", "HEAD~1"]);
        assert_eq!(quick(&repo, &record).unwrap().kind(), "head_moved");
        // A new branch at the same commit moves nothing.
        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["checkout", "-q", "-b", "same"]);
        assert_eq!(quick(&repo, &record), None);
    }

    #[test]
    fn the_quick_check_sees_staged_changes() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        repo.write("src/a.rs", "fn a() { edited }\n");
        repo.git(&["add", "src/a.rs"]);
        let change = quick(&repo, &record).unwrap();
        assert_eq!(change, Change::IndexChanged);
        assert_eq!(change.kind(), "index_changed");
        assert_eq!(change.to_string(), "staged changes differ");

        // A new file added, a file removed, an intent to add, a mode.
        let record = Quick::take(repo.root()).unwrap();
        repo.write("new.rs", "fn new() {}\n");
        repo.git(&["add", "new.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));

        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["rm", "-q", "--cached", "b.md"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));

        let record = Quick::take(repo.root()).unwrap();
        repo.write("later.rs", "fn later() {}\n");
        repo.git(&["add", "-N", "later.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));

        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["update-index", "--chmod=+x", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));

        // Unstaging puts the index back, which is no change from a record
        // taken before the staging. git wrote the file twice since, and
        // the bytes it ends with are the ones the record saw: the
        // checksum says so without the file being read.
        let record = Quick::take(repo.root()).unwrap();
        repo.git(&["update-index", "--chmod=-x", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
        repo.git(&["update-index", "--chmod=+x", "src/a.rs"]);
        assert_eq!(index_stat_of(&repo), record.index_stat);
        assert_eq!(quick(&repo, &record), None);
    }

    #[test]
    fn the_quick_check_misses_what_is_not_staged() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        repo.write("src/a.rs", "fn a() { edited, not staged }\n");
        repo.write("untracked.rs", "fn untracked() {}\n");
        fs::remove_file(repo.root().join("b.md")).unwrap();
        assert_eq!(quick(&repo, &record), None);
        // The full check sees each of them.
        let taken = Taken::take(repo.root()).unwrap();
        repo.write("src/a.rs", "fn a() { edited again, not staged }\n");
        assert_eq!(quick(&repo, &taken.quick), None);
        assert_eq!(
            check(&repo, &taken.snapshot).unwrap().kind(),
            "files_changed"
        );
    }

    #[test]
    fn a_refresh_of_gits_index_is_no_change() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        // A touched file makes git cache its new stat: `git status` does
        // the same refresh. The index file is written, and stages the same.
        repo.touch("src/a.rs");
        repo.git(&["update-index", "--refresh"]);
        assert_ne!(index_stat_of(&repo), record.index_stat);
        assert_eq!(quick(&repo, &record), None);
        repo.touch("b.md");
        repo.git(&["status", "--porcelain"]);
        assert_eq!(quick(&repo, &record), None);
        // A staged change after the refresh still shows.
        repo.write("b.md", "# b, edited\n");
        repo.git(&["add", "b.md"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[test]
    fn an_index_the_digest_cannot_read_changes_with_any_write() {
        let repo = Repo::new();
        repo.git(&["update-index", "--split-index"]);
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(record.index_digest, "");
        assert_eq!(quick(&repo, &record), None);
        repo.touch("src/a.rs");
        repo.git(&["update-index", "--refresh"]);
        assert_ne!(index_stat_of(&repo), record.index_stat);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_git_directory_is_read_like_any_other() {
        let repo = Repo::new();
        let elsewhere = tempfile::tempdir().unwrap();
        let real = elsewhere.path().join("real.git");
        fs::rename(repo.root().join(".git"), &real).unwrap();
        std::os::unix::fs::symlink(&real, repo.root().join(".git")).unwrap();
        // HEAD is read in process, and the index is judged.
        assert!(head_in_process(repo.root()).is_some());
        let record = Quick::take(repo.root()).unwrap();
        assert!(!record.index_stat.is_empty() && !record.index_digest.is_empty());
        assert_eq!(quick(&repo, &record), None);
        repo.write("src/a.rs", "fn a() { staged }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(quick(&repo, &record), None);
    }

    // Linux only: other systems refuse a file name that isn't UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_git_directory_only_git_can_name_is_asked_of_git() {
        use std::os::unix::ffi::OsStrExt as _;

        // The `.git` file names the directory through a link whose name
        // isn't UTF-8, so `gitdir` can't read the file. git can, and
        // answers with the directory the link leads to.
        let repo = Repo::new();
        let elsewhere = tempfile::tempdir().unwrap();
        let real = elsewhere.path().join("real.git");
        fs::rename(repo.root().join(".git"), &real).unwrap();
        let link = elsewhere
            .path()
            .join(std::ffi::OsStr::from_bytes(b"link-\xff.git"));
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut text = b"gitdir: ".to_vec();
        text.extend_from_slice(link.as_os_str().as_bytes());
        text.push(b'\n');
        fs::write(repo.root().join(".git"), text).unwrap();
        assert_eq!(gitdir(repo.root()), None);
        assert_eq!(
            index_gitdir(repo.root()),
            Some(fs::canonicalize(&real).unwrap())
        );
        let record = Quick::take(repo.root()).unwrap();
        assert!(record.judges_index());
        assert_eq!(quick(&repo, &record), None);
        repo.write("src/a.rs", "fn a() { staged }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[test]
    fn a_fresh_repository_with_no_index_file_is_fresh_until_one_appears() {
        let repo = Repo::new();
        fs::remove_file(repo.root().join(".git/index")).unwrap();
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(record.index_stat, "-");
        assert!(record.judges_index());
        assert_eq!(quick(&repo, &record), None);
        repo.git(&["reset", "-q"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
        // And an index run clears it.
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(quick(&repo, &record), None);
    }

    #[test]
    fn an_index_that_cannot_be_read_is_not_judged_and_never_a_change() {
        // Not a regular file: a directory stands in for whatever can't be
        // opened as one.
        let repo = Repo::new();
        fs::remove_file(repo.root().join(".git/index")).unwrap();
        fs::create_dir(repo.root().join(".git/index")).unwrap();
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!((&*record.index_stat, &*record.index_digest), ("", ""));
        assert!(!record.judges_index());
        // Every check, and a record taken again, says the same: nothing.
        assert_eq!(quick(&repo, &record), None);
        assert_eq!(quick(&repo, &Quick::take(repo.root()).unwrap()), None);
        // HEAD is still judged.
        let mut moved = record.clone();
        moved.head = "0".repeat(40);
        assert!(matches!(
            quick(&repo, &moved),
            Some(Change::HeadMoved { .. })
        ));
        // Once the file can be read, the record still has nothing to
        // compare it with, whatever is staged. The next index run's has.
        fs::remove_dir(repo.root().join(".git/index")).unwrap();
        repo.git(&["reset", "-q"]);
        repo.write("src/a.rs", "fn a() { staged }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), None);
        let record = Quick::take(repo.root()).unwrap();
        assert!(record.judges_index());
        repo.git(&["reset", "-q"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[cfg(unix)]
    #[test]
    fn an_index_that_is_no_regular_file_is_never_read() {
        // A symlink to a device with no end, and a FIFO no one writes to:
        // reading either would never return. Neither is opened to read.
        let repo = Repo::new();
        let index = repo.root().join(".git/index");
        let gitdir = repo.root().join(".git");
        let real = fs::read(&index).unwrap();

        fs::remove_file(&index).unwrap();
        std::os::unix::fs::symlink("/dev/zero", &index).unwrap();
        assert!(matches!(open_index(&gitdir), Opened::Unreadable));
        assert_eq!(index_stat(&gitdir, 20), "");
        assert_eq!(index_digest(&gitdir, &"0".repeat(40)), None);

        // A symlink to a real index is refused too: only the file itself.
        fs::remove_file(&index).unwrap();
        fs::write(gitdir.join("index.real"), &real).unwrap();
        std::os::unix::fs::symlink("index.real", &index).unwrap();
        assert!(matches!(open_index(&gitdir), Opened::Unreadable));

        fs::remove_file(&index).unwrap();
        let made = Command::new("mkfifo").arg(&index).status().unwrap();
        assert!(made.success());
        assert!(matches!(open_index(&gitdir), Opened::Unreadable));
        assert_eq!(index_stat(&gitdir, 20), "");
        assert_eq!(index_digest(&gitdir, &"0".repeat(40)), None);

        fs::remove_file(&index).unwrap();
        fs::write(&index, &real).unwrap();
        assert!(matches!(open_index(&gitdir), Opened::File(..)));
        assert!(index_digest(&gitdir, &"0".repeat(40)).is_some());
        assert_eq!(index_stat(&gitdir, 0), "");
    }

    /// A stand-in for a git directory whose `index` file holds `content`.
    fn fake_gitdir(content: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("index"), content).unwrap();
        dir
    }

    /// Sets the mtime of `dir`'s index file.
    fn set_index_mtime(dir: &tempfile::TempDir, mtime: SystemTime) {
        File::options()
            .write(true)
            .open(dir.path().join("index"))
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    #[test]
    fn the_index_stat_tells_a_write_that_keeps_inode_size_and_mtime() {
        // What inode reuse in one clock tick looks like: another content
        // behind the same inode, size and mtime. The checksum git ends
        // the file with tells the two apart.
        let old = SystemTime::now() - Duration::from_secs(3600);
        let mut content = vec![7; 64];
        let dir = fake_gitdir(&content);
        set_index_mtime(&dir, old);
        let before = index_stat(dir.path(), 20);
        assert_eq!(before, format!("64 {}", "07".repeat(20)));

        content[63] = 8;
        // Written in place, so the inode stays.
        let mut file = File::options()
            .write(true)
            .open(dir.path().join("index"))
            .unwrap();
        std::io::Write::write_all(&mut file, &content).unwrap();
        drop(file);
        set_index_mtime(&dir, old);
        let after = index_stat(dir.path(), 20);
        assert_ne!(after, before);
    }

    #[test]
    fn the_index_stat_is_the_same_for_the_same_bytes_in_a_new_file() {
        // git often writes its index again with nothing in it changed: a
        // new inode and mtime, the same checksum. That is no write to
        // look into.
        let dir = fake_gitdir(&[7; 64]);
        let before = index_stat(dir.path(), 20);
        fs::write(dir.path().join("index.lock"), [7; 64]).unwrap();
        fs::rename(dir.path().join("index.lock"), dir.path().join("index")).unwrap();
        assert_eq!(index_stat(dir.path(), 20), before);
    }

    #[test]
    fn an_index_with_no_checksum_is_racy_while_it_is_new() {
        // `index.skipHash` leaves the checksum zero, so the stat is all
        // there is, and it proves nothing about a file just written.
        let mut content = vec![7; 64];
        content[44..].fill(0);
        let dir = fake_gitdir(&content);
        assert_eq!(index_stat(dir.path(), 20), "");
        set_index_mtime(&dir, SystemTime::now() - Duration::from_secs(3600));
        let settled = index_stat(dir.path(), 20);
        assert!(settled.ends_with(" -"), "{settled}");
        assert_eq!(settled.split(' ').count(), 4, "{settled}");
        // The stat is all that record has, so a new file moves it.
        set_index_mtime(&dir, SystemTime::now() - Duration::from_secs(1800));
        assert_ne!(index_stat(dir.path(), 20), settled);
        // With a checksum, a file just written needs no such wait.
        let dir = fake_gitdir(&[7; 64]);
        assert_eq!(
            index_stat(dir.path(), 20),
            format!("64 {}", "07".repeat(20))
        );
        // Too short to hold a checksum, or missing.
        assert_eq!(index_stat(fake_gitdir(&[7; 19]).path(), 20), "");
        assert_eq!(index_stat(tempfile::tempdir().unwrap().path(), 20), "-");
    }

    #[test]
    fn a_record_taken_right_after_a_commit_still_takes_the_fast_path() {
        // A git hook indexes straight after git wrote its index: the
        // checksum, not a wait, is what makes the stat trustworthy.
        let repo = Repo::new();
        repo.write("src/a.rs", "fn a() { edited }\n");
        repo.commit();
        let record = Quick::take(repo.root()).unwrap();
        assert!(!record.index_stat.is_empty());
        assert_eq!(record.index_stat.split(' ').count(), 2);
        assert_eq!(index_stat_of(&repo), record.index_stat);
    }

    /// A version 4 index of `count` entries, each adding one byte to the
    /// path before it: the shape that makes hashing whole paths quadratic.
    fn crafted_v4(count: u32) -> Vec<u8> {
        let mut bytes = b"DIRC".to_vec();
        bytes.extend(4_u32.to_be_bytes());
        bytes.extend(count.to_be_bytes());
        for _ in 0..count {
            bytes.extend([0; 40]); // stat
            bytes.extend([1; 20]); // object id
            bytes.extend([0; 2]); // flags
            bytes.push(0); // strip nothing
            bytes.extend(b"a\0");
        }
        bytes.extend([9; 20]);
        bytes
    }

    #[test]
    fn the_digest_hashes_no_more_than_the_file_holds() {
        let count = 5_000;
        let bytes = crafted_v4(count);
        let (_, hashed) = entries_digest_counted(&bytes, 20).unwrap();
        // Whole paths would be 1 + 2 + … + 5,000 bytes, over 12 million.
        let per_entry = 4 + 20 + 2 + 2 + 8 + 1;
        assert!(hashed <= bytes.len() + per_entry * 5_000, "{hashed}");
        assert!(hashed < 250_000, "{hashed}");
        // And for a real index: its own bytes, plus the shared length.
        let repo = Repo::new();
        let real = fs::read(repo.root().join(".git/index")).unwrap();
        let (_, hashed) = entries_digest_counted(&real, 20).unwrap();
        assert!(hashed <= real.len() + 8 * 3, "{hashed}");
    }

    #[test]
    fn the_digest_tells_paths_apart_however_they_share_a_prefix() {
        // The same entries with one path changed give another digest,
        // whether the change is inside the shared prefix or after it.
        let entry = |strip: u8, added: &[u8]| {
            let mut bytes = vec![0; 40];
            bytes.extend([1; 20]);
            bytes.extend([0; 2]);
            bytes.push(strip);
            bytes.extend(added);
            bytes.push(0);
            bytes
        };
        let index = |entries: &[Vec<u8>]| {
            let mut bytes = b"DIRC".to_vec();
            bytes.extend(4_u32.to_be_bytes());
            bytes.extend(u32::try_from(entries.len()).unwrap().to_be_bytes());
            bytes.extend(entries.concat());
            bytes.extend([9; 20]);
            entries_digest(&bytes, 20).unwrap()
        };
        // `src/a` then `src/ab`, written three ways.
        let shared = index(&[entry(0, b"src/a"), entry(0, b"b")]);
        let partly = index(&[entry(0, b"src/a"), entry(2, b"/ab")]);
        let whole = index(&[entry(0, b"src/a"), entry(5, b"src/ab")]);
        assert_eq!(shared, partly);
        assert_eq!(shared, whole);
        for other in [
            index(&[entry(0, b"src/a"), entry(0, b"c")]),
            index(&[entry(0, b"src/a"), entry(1, b"bb")]),
            index(&[entry(0, b"src/b"), entry(1, b"ab")]),
            index(&[entry(0, b"src/a")]),
        ] {
            assert_ne!(other, shared);
        }
        // Stripping more than the path before holds is not an index.
        let mut bad = b"DIRC".to_vec();
        bad.extend(4_u32.to_be_bytes());
        bad.extend(1_u32.to_be_bytes());
        bad.extend(entry(1, b"a"));
        bad.extend([9; 20]);
        assert_eq!(entries_digest(&bad, 20), None);
    }

    #[test]
    fn a_record_whose_stat_proves_nothing_compares_the_digest() {
        let repo = Repo::new();
        let mut record = Quick::take(repo.root()).unwrap();
        record.index_stat = String::new();
        assert_eq!(quick(&repo, &record), None);
        repo.write("src/a.rs", "fn a() { edited }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[test]
    fn the_quick_check_reads_a_linked_worktrees_own_index() {
        let repo = Repo::new();
        let linked = tempfile::tempdir().unwrap();
        let path = linked.path().join("wt");
        repo.git(&["worktree", "add", "-q", path.to_str().unwrap(), "-b", "wt"]);
        let record = Quick::take(&path).unwrap();
        assert_eq!(record.index_digest.len(), 64);
        assert_eq!(record.check(&path).unwrap(), None);
        // A staged change in the main work tree is not this one's.
        repo.write("src/a.rs", "fn a() { edited }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(record.check(&path).unwrap(), None);
        fs::write(path.join("b.md"), "# b in the linked tree\n").unwrap();
        let status = Command::new("git")
            .arg("-C")
            .arg(&path)
            .args(["add", "b.md"])
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(record.check(&path).unwrap(), Some(Change::IndexChanged));
    }

    /// The digest of `repo`'s index file.
    fn digest_of_index(repo: &Repo, oid_len: usize) -> Option<String> {
        entries_digest(&fs::read(repo.root().join(".git/index")).unwrap(), oid_len)
    }

    #[test]
    fn the_digest_is_the_same_in_every_index_version() {
        let repo = Repo::new();
        repo.write("src/deep/er/c.rs", "fn c() {}\n");
        repo.write("src/deep/d.rs", "fn d() {}\n");
        repo.git(&["add", "-A"]);
        // An extended flag makes git write version 3.
        repo.write("later.rs", "fn later() {}\n");
        repo.git(&["add", "-N", "later.rs"]);
        let version = |repo: &Repo| fs::read(repo.root().join(".git/index")).unwrap()[7];
        let mut digests = Vec::new();
        for wanted in [2, 3, 4] {
            repo.git(&["update-index", "--index-version", &wanted.to_string()]);
            if wanted != 2 {
                assert_eq!(version(&repo), wanted);
            }
            digests.push(digest_of_index(&repo, 20).unwrap());
        }
        assert_eq!(digests[0], digests[1]);
        assert_eq!(digests[1], digests[2]);
    }

    #[test]
    fn the_digest_reads_a_sha256_repository() {
        let dir = tempfile::tempdir().unwrap();
        let init = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(["init", "-q", "-b", "main", "--object-format=sha256"])
            .env_remove("GIT_DIR")
            .status()
            .unwrap();
        assert!(init.success());
        let repo = Repo { dir };
        repo.write("src/a.rs", "fn a() {}\n");
        repo.commit();
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(record.head.len(), 64);
        assert_eq!(record.index_digest.len(), 64);
        assert_eq!(digest_of_index(&repo, 20), None);
        repo.touch("src/a.rs");
        repo.git(&["update-index", "--refresh"]);
        assert_eq!(quick(&repo, &record), None);
        repo.write("src/a.rs", "fn a() { edited }\n");
        repo.git(&["add", "src/a.rs"]);
        assert_eq!(quick(&repo, &record), Some(Change::IndexChanged));
    }

    #[test]
    fn the_digest_refuses_what_is_not_an_index() {
        let repo = Repo::new();
        let bytes = fs::read(repo.root().join(".git/index")).unwrap();
        assert!(entries_digest(&bytes, 20).is_some());
        assert_eq!(entries_digest(b"", 20), None);
        assert_eq!(entries_digest(b"DIRC", 20), None);
        assert_eq!(entries_digest(&bytes[..bytes.len() - 1], 20), None);
        assert_eq!(entries_digest(&bytes[..bytes.len() / 2], 20), None);
        let mut other = bytes.clone();
        other[..4].copy_from_slice(b"NOPE");
        assert_eq!(entries_digest(&other, 20), None);
        let mut version = bytes.clone();
        version[7] = 5;
        assert_eq!(entries_digest(&version, 20), None);
        // More entries claimed than the file holds.
        let mut count = bytes.clone();
        count[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(entries_digest(&count, 20), None);
        // The digest reads only the file's own bytes, whatever they are.
        for cut in 0..bytes.len() {
            let _ = entries_digest(&bytes[..cut], 20);
            let mut flipped = bytes.clone();
            flipped[cut] ^= 0xff;
            let _ = entries_digest(&flipped, 20);
        }
    }

    #[test]
    fn a_quick_record_round_trips_and_refuses_another_form() {
        let repo = Repo::new();
        let record = Quick::take(repo.root()).unwrap();
        assert_eq!(Quick::decode(&record.encode()), Some(record.clone()));
        let empty = Quick {
            index_stat: String::new(),
            index_digest: String::new(),
            ..record.clone()
        };
        assert_eq!(Quick::decode(&empty.encode()), Some(empty));
        for bad in [
            "",
            "1",
            "1\tnot-a-commit\t-\t",
            &record.encode().replacen('1', "2", 1),
            &format!("{}\textra", record.encode()),
        ] {
            assert_eq!(Quick::decode(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn fresh_right_after_take() {
        let repo = Repo::new();
        repo.write("dirty.rs", "untracked\n");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert_eq!(check(&repo, &snapshot), None);
        assert_eq!(snapshot.head, repo.git(&["rev-parse", "HEAD"]));
        assert_eq!(snapshot.untracked, ["dirty.rs"]);
        let paths: Vec<_> = snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, [".gitignore", "b.md", "dirty.rs", "src/a.rs"]);
        let dirs: Vec<_> = snapshot.dirs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(dirs, ["", "src"]);
    }

    #[test]
    fn a_commit_moves_head() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        let from = snapshot.head.clone();
        repo.git(&["commit", "-q", "--allow-empty", "-m", "next"]);
        let to = repo.git(&["rev-parse", "HEAD"]);
        let change = check(&repo, &snapshot).unwrap();
        assert_eq!(change, Change::HeadMoved { from, to });
        assert_eq!(change.kind(), "head_moved");
    }

    #[test]
    fn a_checkout_of_another_branch_moves_head() {
        let repo = Repo::new();
        repo.git(&["checkout", "-q", "-b", "other"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "other"]);
        repo.git(&["checkout", "-q", "main"]);
        let snapshot = Snapshot::take(repo.root()).unwrap();
        repo.git(&["checkout", "-q", "other"]);
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::HeadMoved { .. })
        ));
    }

    #[test]
    fn an_edit_to_a_clean_file_changes_it() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        repo.write("src/a.rs", "fn a() { edited }\n");
        let change = check(&repo, &snapshot).unwrap();
        assert_eq!(
            change,
            Change::FileChanged {
                path: "src/a.rs".to_owned()
            }
        );
        assert_eq!(change.kind(), "files_changed");
        assert_eq!(change.to_string(), "src/a.rs changed");
    }

    #[test]
    fn an_edit_of_the_same_size_changes_it_by_mtime() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        repo.write("b.md", "# c\n");
        repo.touch("b.md");
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "b.md"
        ));
    }

    #[test]
    fn an_edit_to_an_already_dirty_file_changes_it() {
        let repo = Repo::new();
        repo.write("src/a.rs", "fn a() { dirty }\n");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert_eq!(check(&repo, &snapshot), None);
        repo.write("src/a.rs", "fn a() { dirtier still }\n");
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "src/a.rs"
        ));
    }

    #[test]
    fn a_deleted_file_changes_it() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        fs::remove_file(repo.root().join("b.md")).unwrap();
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "b.md"
        ));
    }

    #[test]
    fn a_large_checkout_reports_its_first_change_in_path_order() {
        let repo = Repo::new();
        for n in 0..PER_THREAD * 4 + 10 {
            repo.write(&format!("many/{n:05}.txt"), "x\n");
        }
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.len() > PER_THREAD * 4);
        assert_eq!(check(&repo, &snapshot), None);
        // One change near the end, in the last thread's run, and one in
        // the middle: the earlier path wins whichever thread finds it.
        repo.write("many/01030.txt", "edited\n");
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "many/01030.txt"
        ));
        repo.write("many/00500.txt", "edited\n");
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "many/00500.txt"
        ));
    }

    #[test]
    fn a_new_untracked_file_is_added() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        repo.write("src/new.rs", "fn new() {}\n");
        repo.touch("src");
        let change = check(&repo, &snapshot).unwrap();
        assert_eq!(change, Change::UntrackedAdded);
        assert_eq!(change.kind(), "untracked_added");
    }

    #[test]
    fn a_new_tree_under_a_directory_of_only_directories_is_added() {
        let repo = Repo::new();
        repo.write("crates/one/src/lib.rs", "fn one() {}\n");
        repo.commit();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        let dirs: Vec<_> = snapshot.dirs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(dirs, ["", "crates", "crates/one", "crates/one/src", "src"]);
        // Only `crates/` and the new directories change: no directory that
        // holds a listed file directly does.
        repo.write("crates/two/src/lib.rs", "fn two() {}\n");
        repo.touch("crates");
        assert_eq!(check(&repo, &snapshot), Some(Change::UntrackedAdded));
    }

    #[test]
    fn a_write_inside_a_submodule_stays_fresh() {
        let repo = Repo::new();
        let sha = repo.git(&["rev-parse", "HEAD"]);
        fs::create_dir(repo.root().join("sub")).unwrap();
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},sub"),
        ]);
        repo.git(&["commit", "-q", "-m", "submodule"]);
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.iter().all(|f| f.path != "sub"));
        repo.write("sub/build.out", "noise\n");
        repo.touch("sub");
        assert_eq!(check(&repo, &snapshot), None);
    }

    #[test]
    fn a_new_ignored_file_stays_fresh() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        repo.write("src/build.log", "noise\n");
        repo.touch("src");
        assert_eq!(check(&repo, &snapshot), None);
    }

    /// Sets the mtime of `path`, a file or directory, a minute back, so
    /// the snapshot doesn't count it as racy.
    fn settle(repo: &Repo, path: &str) {
        let earlier = SystemTime::now() - Duration::from_secs(60);
        File::open(repo.root().join(path))
            .unwrap()
            .set_modified(earlier)
            .unwrap();
    }

    #[test]
    fn a_same_size_edit_in_the_snapshots_tick_changes_it() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        let before = snapshot.files.iter().find(|f| f.path == "b.md").unwrap();
        let mtime = before.stat.unwrap().mtime_ns;
        assert!(before.digest.is_some(), "a file just written is racy");
        // The same size, and the same mtime: an edit in the same tick of
        // the file system's clock as the snapshot's stat.
        repo.write("b.md", "# c\n");
        let at = std::time::UNIX_EPOCH + Duration::from_nanos(u64::try_from(mtime).unwrap());
        File::open(repo.root().join("b.md"))
            .unwrap()
            .set_modified(at)
            .unwrap();
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "b.md"
        ));
    }

    #[test]
    fn a_racy_file_left_alone_stays_fresh() {
        let repo = Repo::new();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.iter().all(|f| f.digest.is_some()));
        assert!(snapshot.dirs.iter().all(|d| d.mtime_ns.is_none()));
        assert_eq!(check(&repo, &snapshot), None);
    }

    #[test]
    fn a_settled_file_and_directory_are_not_racy() {
        let repo = Repo::new();
        for path in ["b.md", "src/a.rs", ".gitignore", "src", "."] {
            settle(&repo, path);
        }
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.iter().all(|f| f.digest.is_none()));
        assert!(snapshot.dirs.iter().all(|d| d.mtime_ns.is_some()));
        assert_eq!(check(&repo, &snapshot), None);
    }

    #[test]
    fn a_new_file_in_a_directory_holding_no_listed_file_is_added() {
        let repo = Repo::new();
        repo.write(".gitignore", "*.log\ntarget/\n");
        repo.write("logs/x.log", "noise\n");
        repo.write("target/debug/out", "noise\n");
        fs::create_dir(repo.root().join("src/feature")).unwrap();
        repo.commit();
        for path in [
            "b.md",
            "src/a.rs",
            ".gitignore",
            "src/feature",
            "src",
            "logs",
            "target",
            ".",
        ] {
            settle(&repo, path);
        }
        let snapshot = Snapshot::take(repo.root()).unwrap();
        let dirs: Vec<_> = snapshot.dirs.iter().map(|d| d.path.as_str()).collect();
        // An empty directory and one of only ignored files are watched; an
        // ignored directory isn't.
        assert_eq!(dirs, ["", "logs", "src", "src/feature"]);
        assert_eq!(check(&repo, &snapshot), None);
        repo.write("src/feature/mod.rs", "fn feature() {}\n");
        repo.touch("src/feature");
        assert_eq!(check(&repo, &snapshot), Some(Change::UntrackedAdded));
    }

    #[test]
    fn the_root_is_watched_when_every_tracked_path_is_a_submodule() {
        let repo = Repo::new();
        let sha = repo.git(&["rev-parse", "HEAD"]);
        repo.git(&["rm", "-q", "-r", "--cached", "."]);
        for path in [".gitignore", "b.md", "src/a.rs"] {
            fs::remove_file(repo.root().join(path)).unwrap();
        }
        fs::remove_dir(repo.root().join("src")).unwrap();
        fs::create_dir(repo.root().join("sub")).unwrap();
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},sub"),
        ]);
        repo.git(&["commit", "-q", "-m", "only a submodule"]);
        settle(&repo, ".");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.is_empty());
        assert!(snapshot.dirs.iter().any(|d| d.path.is_empty()));
        repo.write("new.rs", "fn new() {}\n");
        repo.touch(".");
        assert_eq!(check(&repo, &snapshot), Some(Change::UntrackedAdded));
    }

    #[test]
    fn head_resolves_a_packed_ref_in_process() {
        let repo = Repo::new();
        repo.git(&["pack-refs", "--all"]);
        assert!(!repo.root().join(".git/refs/heads/main").exists());
        assert_eq!(
            head_in_process(repo.root()),
            Some(repo.git(&["rev-parse", "HEAD"]))
        );
    }

    #[test]
    fn head_resolves_a_linked_worktree_in_process() {
        let repo = Repo::new();
        let parent = tempfile::tempdir().unwrap();
        let linked = parent.path().join("linked");
        repo.git(&[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "main moves on"]);
        let expected = Command::new("git")
            .arg("-C")
            .arg(&linked)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let expected = String::from_utf8(expected.stdout).unwrap();
        assert_eq!(
            head_in_process(&linked).as_deref(),
            Some(expected.trim_end())
        );
        assert_ne!(head_in_process(&linked), head_in_process(repo.root()));
    }

    #[test]
    fn head_resolves_a_detached_head_in_process() {
        let repo = Repo::new();
        let sha = repo.git(&["rev-parse", "HEAD"]);
        repo.git(&["checkout", "-q", "--detach"]);
        assert_eq!(head_in_process(repo.root()), Some(sha));
    }

    #[test]
    fn head_falls_back_to_git_for_an_unknown_layout() {
        let repo = Repo::new();
        // A symbolic ref chain: HEAD -> refs/heads/alias -> refs/heads/main.
        repo.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
        repo.git(&["symbolic-ref", "HEAD", "refs/heads/alias"]);
        assert_eq!(head_in_process(repo.root()), None);
        assert_eq!(head(repo.root()).unwrap(), repo.git(&["rev-parse", "HEAD"]));
    }

    #[test]
    fn blobs_round_trip() {
        let repo = Repo::new();
        repo.write("dirty.rs", "x\n");
        fs::remove_file(repo.root().join("b.md")).unwrap();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(
            snapshot
                .files
                .iter()
                .any(|f| f.path == "b.md" && f.stat.is_none())
        );
        let back = Snapshot::decode(
            Path::new("c.db"),
            snapshot.head.clone(),
            &snapshot.files_blob(),
            &snapshot.dirs_blob(),
            &snapshot.untracked_blob(),
            snapshot.git_state.clone(),
        )
        .unwrap();
        assert_eq!(back, snapshot);
    }

    #[test]
    fn decode_rejects_a_malformed_blob() {
        let decode = |files: &[u8], dirs: &[u8]| {
            Snapshot::decode(
                Path::new("c.db"),
                "h".to_owned(),
                files,
                dirs,
                b"",
                String::new(),
            )
        };
        for files in [
            &b"a.rs\0"[..],
            b"a.rs\x0012\x00x\x00",
            b"a.rs\0-\0",
            // A path that would leave the root.
            b"/etc/passwd\0-\0-\0-\0",
            b"../x\0-\0-\0-\0",
            b"src/../../x\0-\0-\0-\0",
            b"\0-\0-\0-\0",
        ] {
            let err = decode(files, b"").unwrap_err();
            assert!(matches!(err, Error::InvalidCorpus { .. }), "{err:?}");
        }
        for dirs in [&b"src\0"[..], b"/etc\0-\0", b"..\0-\0"] {
            let err = decode(b"", dirs).unwrap_err();
            assert!(matches!(err, Error::InvalidCorpus { .. }), "{err:?}");
        }
        decode(b"src/a.rs\0-\0-\0-\0", b"\0-\0src\0-\0").unwrap();
    }

    /// The SHA-256 of `bytes` in hex, as a digest records it.
    fn sha(bytes: &[u8]) -> String {
        hex(Sha256::digest(bytes).as_slice())
    }

    fn digest_of<'a>(snapshot: &'a Snapshot, path: &str) -> &'a str {
        snapshot
            .files
            .iter()
            .find(|f| f.path == path)
            .and_then(|f| f.digest.as_deref())
            .unwrap_or_else(|| panic!("no digest for {path}: {snapshot:?}"))
    }

    /// Commits a symlink `link` to `target` and takes a snapshot while it
    /// is racy, so its digest is taken.
    #[cfg(unix)]
    fn racy_link(target: &Path) -> (Repo, Snapshot) {
        let repo = Repo::new();
        std::os::unix::fs::symlink(target, repo.root().join("link")).unwrap();
        repo.commit();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        (repo, snapshot)
    }

    #[test]
    #[cfg(unix)]
    fn a_symlink_to_dev_zero_is_hashed_by_its_target_text() {
        // Read through, the link would never end.
        let (repo, snapshot) = racy_link(Path::new("/dev/zero"));
        assert_eq!(digest_of(&snapshot, "link"), sha(b"/dev/zero"));
        assert_eq!(check(&repo, &snapshot), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_symlink_to_a_fifo_is_hashed_by_its_target_text() {
        // Read through, the open would wait for a writer forever.
        let outside = tempfile::tempdir().unwrap();
        let fifo = outside.path().join("pipe");
        let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        let (repo, snapshot) = racy_link(&fifo);
        assert_eq!(
            digest_of(&snapshot, "link"),
            sha(fifo.as_os_str().as_encoded_bytes())
        );
        assert_eq!(check(&repo, &snapshot), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_fifo_in_the_tree_is_not_opened() {
        let repo = Repo::new();
        let made = Command::new("mkfifo")
            .arg(repo.root().join("pipe"))
            .status()
            .unwrap();
        assert!(made.success());
        assert_eq!(digest(&repo.root().join("pipe")), "");
        assert!(open_regular(&repo.root().join("pipe")).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn a_symlink_to_a_file_outside_the_tree_never_records_its_content() {
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("credentials");
        fs::write(&secret, "secret\n").unwrap();
        let (repo, snapshot) = racy_link(&secret);
        let recorded = digest_of(&snapshot, "link");
        assert_ne!(recorded, sha(b"secret\n"));
        assert_eq!(recorded, sha(secret.as_os_str().as_encoded_bytes()));
        // Editing the outside file isn't a change to the checkout.
        fs::write(&secret, "rotated\n").unwrap();
        assert_eq!(check(&repo, &snapshot), None);
        // Opening the link itself is refused.
        assert!(open_regular(&repo.root().join("link")).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn a_retargeted_symlink_changes_it() {
        let (repo, snapshot) = racy_link(Path::new("aaaa"));
        let link = repo.root().join("link");
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("bbbb", &link).unwrap();
        // The same length, so only the digest tells.
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "link"
        ));
    }

    #[test]
    fn a_racy_file_over_the_cap_is_not_hashed_and_counts_as_changed() {
        let repo = Repo::new();
        let big = usize::try_from(MAX_DIGEST_BYTES).unwrap() + 1;
        repo.write("big.bin", &"x".repeat(big));
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert_eq!(digest_of(&snapshot, "big.bin"), UNHASHED);
        assert!(matches!(
            check(&repo, &snapshot),
            Some(Change::FileChanged { path }) if path == "big.bin"
        ));
        // At the cap, it is hashed.
        repo.write("big.bin", &"x".repeat(big - 1));
        assert_eq!(
            digest(&repo.root().join("big.bin")),
            sha("x".repeat(big - 1).as_bytes())
        );
    }

    /// Writes `info/exclude` with `rules` and sets its mtime a minute back,
    /// so the snapshot doesn't count it as racy.
    fn settled_exclude(repo: &Repo, rules: &str) {
        let exclude = repo.root().join(".git/info/exclude");
        fs::create_dir_all(exclude.parent().unwrap()).unwrap();
        fs::write(&exclude, rules).unwrap();
        settle(repo, ".git/info/exclude");
    }

    #[test]
    fn a_forced_add_of_an_ignored_file_changes_the_listing() {
        let repo = Repo::new();
        repo.write("keep.log", "noise\n");
        settled_exclude(&repo, "");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(!snapshot.git_state.is_empty());
        assert_eq!(check(&repo, &snapshot), None);
        repo.git(&["add", "-f", "keep.log"]);
        let change = check(&repo, &snapshot).unwrap();
        assert_eq!(change, Change::ListingChanged);
        assert_eq!(change.kind(), "listing_changed");
    }

    #[test]
    fn an_untracking_of_a_now_ignored_file_changes_the_listing() {
        let repo = Repo::new();
        repo.write("old.log", "noise\n");
        repo.git(&["add", "-f", "old.log"]);
        repo.commit();
        settled_exclude(&repo, "");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(snapshot.files.iter().any(|f| f.path == "old.log"));
        repo.git(&["rm", "-q", "--cached", "old.log"]);
        assert_eq!(check(&repo, &snapshot), Some(Change::ListingChanged));
    }

    #[test]
    fn an_edit_to_info_exclude_changes_the_listing() {
        let repo = Repo::new();
        repo.write("notes.txt", "untracked\n");
        settled_exclude(&repo, "");
        // Settled directories, so the untracked list isn't asked for.
        settle(&repo, ".");
        settle(&repo, "src");
        let exclude = repo.root().join(".git/info/exclude");
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert!(!snapshot.git_state.is_empty());
        assert!(snapshot.untracked.contains(&"notes.txt".to_owned()));
        fs::write(&exclude, "notes.txt\n").unwrap();
        assert_eq!(check(&repo, &snapshot), Some(Change::ListingChanged));
    }

    #[test]
    fn a_racy_info_exclude_always_compares_the_listing() {
        let repo = Repo::new();
        let exclude = repo.root().join(".git/info/exclude");
        fs::create_dir_all(exclude.parent().unwrap()).unwrap();
        fs::write(&exclude, "").unwrap();
        let snapshot = Snapshot::take(repo.root()).unwrap();
        assert_eq!(snapshot.git_state, "");
        assert_eq!(check(&repo, &snapshot), None);
    }
}
