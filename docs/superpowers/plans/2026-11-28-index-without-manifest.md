# Index the current repository without a manifest (#336) Implementation Plan

**Goal:** `codecite index` with no corpus argument, run anywhere inside a git
work tree, indexes that tree as one `local` source into a corpus named after
the tree's root directory, and prints the corpus name and file. An optional
`.codecite.toml` at the root sets `name`, `include`, `exclude` and `roles`.
Named manifests (`codecite index <corpus>`) keep working unchanged.

**Architecture:** A new `repo` module in `codecite-index` does three things:
finds the work tree's root from a directory (`git rev-parse`, through the
walk's hardened `git::run`), reads `.codecite.toml` into a `RepoConfig`, and
builds an in-memory `Manifest` holding one `LocalSource`. The CLI's `index`
then runs the same `index_corpus` path a manifest takes. After it takes the
corpus's index lock, the CLI refuses a name whose existing corpus holds
anything but this tree from an earlier work-tree run.

**Tech stack:** Rust (serde, toml, clap), git subprocesses.

**Decisions** (#336):

- A root directory whose name isn't a valid corpus name (a space, a leading
  `.`) is an error saying to set `name` in `.codecite.toml`; codecite never
  rewrites the name, so a corpus name is always one the user can predict.
- The local source is named after the corpus, so citations read
  `<corpus>@<sha>:path`, as with a manifest whose source name matches.
- A corpus built without a manifest records no `manifest_path`: a local
  source pins nothing, so there is nothing for the pins check to read. The
  run records or clears it in its own transaction (`index_corpus` takes the
  manifest path), so a corpus never holds a manifest's sources without it.
- A linked worktree whose directory has the main checkout's name is named
  `<name>-<8 hex of sha256(root)>`, so worktrees, central to how this repo is
  worked, never share a corpus with the main checkout.
- `--manifest` and `--print-hashes` need a corpus (clap `requires`): a
  manifest names its corpus, and a local tree has no documents to hash.
- The SCIP opt-in lives in per-user config (#236), so `docs/design.md`'s
  decision row saying `.codecite.toml` opts in is corrected here, as the
  issue says.

---

## Task 1: find the work tree's root

Files: `crates/codecite-index/src/repo.rs` (new),
`crates/codecite-index/src/walk/git.rs`, `crates/codecite-index/src/lib.rs`.

1. Tests first (`repo.rs`, using `test_repo::Repo`):
   - from a subdirectory of a repository, `work_tree_root` returns the
     canonical root;
   - a git worktree (`git worktree add`, so `.git` is a file) returns the
     worktree's own root, not the main checkout's;
   - a submodule's directory returns the submodule's root (add one with
     `git -c protocol.file.allow=always submodule add <path>`);
   - a bare repository (`git init --bare`) and a directory inside a `.git`
     directory are `RepoError::NoWorkTree`;
   - a plain temporary directory is `RepoError::NotARepository`.
2. Implement `pub fn work_tree_root(dir: &Path) -> Result<PathBuf,
   RepoError>` with two `git::run` calls (make `run` and `canonical`
   `pub(crate)`; `run` sets `LC_ALL=C`). First `git rev-parse
   --is-bare-repository --is-inside-git-dir`: a failed command whose stderr
   says the directory is not a git repository is `NotARepository`, and
   `true` on either line is `NoWorkTree`. Then `git rev-parse
   --show-toplevel`, whose output `git::path_line` turns into a path (only
   the trailing newline dropped, raw bytes on Unix), canonicalized.
   - Learn: `thiserror`'s `#[error("...")]` turns each enum variant into a
     `Display` message, so the CLI prints the error as written.
3. `RepoError` messages say what to do: outside a repository, "not inside a
   git work tree: run `codecite index` inside a repository, or name a corpus
   (`codecite index <corpus>`) to read its manifest"; a bare repository,
   "<path> has no work tree (a bare repository or a .git directory): run
   `codecite index` in a checkout". The CLI turns `RepoError` into its error
   directly; `codecite-index`'s `Error` gets no variant for it.
4. Commit: `feat(index): find the git work tree to index without a manifest
   (#336)`.

## Task 2: read `.codecite.toml`

Files: `crates/codecite-index/src/repo.rs`.

1. Tests first:
   - no file gives the default config (no name, no globs, default roles);
   - `name`, `include`, `exclude` and `[roles]` are read;
   - an unknown key is an error naming it (`unknown field `nmae``);
   - a `scip` (or `scip_sha256`) key is an error saying SCIP indexers are
     turned on in per-user config, never by the repository (#236);
   - a bad role glob is an error naming the role, as in a manifest;
   - a `.codecite.toml` that is a directory or over `MAX_MANIFEST_SIZE` is
     an error, not a hang.
2. Implement `RepoConfig { name: Option<String>, include, exclude, roles:
   RoleGlobs }` with `#[serde(deny_unknown_fields)]`, and
   `RepoConfig::load(root) -> Result<(RepoConfig, Option<String>), RepoError>`
   returning the text too (its sha256 becomes the manifest hash). Check for
   `scip`/`scip_sha256` on the raw `toml::Table` first so that key gets its
   own message rather than serde's unknown-field one.
   - Learn: `#[serde(deny_unknown_fields)]` makes a typo an error instead of
     a silently ignored setting.
3. Reuse the manifest's role-glob check (`manifest::check_roles`, made
   `pub(crate)`).
4. Commit: `feat(index): read .codecite.toml at a repository's root (#336)`.

## Task 3: build the manifest for a work tree

Files: `crates/codecite-index/src/repo.rs`, `crates/codecite-index/src/lib.rs`.

1. Tests first:
   - `RepoCorpus::discover(dir)` from a subdirectory names the corpus after
     the root directory, and its one `LocalSource` has `path` = root,
     `name` = the corpus name, no license and no class, the config's globs
     and roles, and no SCIP;
   - `name` in `.codecite.toml` overrides the directory name;
   - a root named `has space` (or `.hidden`) is an error saying to set
     `name` in `.codecite.toml`, naming the directory;
   - `index_corpus` over the built manifest indexes the tree (one store
     test, as `index.rs`'s local-source tests do).
2. Implement `pub struct RepoCorpus { root, config_path: Option<PathBuf>,
   manifest: Manifest }` and `discover`. `Manifest`'s `sha256` is the
   config text's hash (the empty string's when there is no file);
   `max_age_days` is the default.
   - Learn: building a `Manifest` value directly (struct literal) instead of
     parsing TOML keeps one indexing path for both ways of defining a
     corpus.
3. Commit: `feat(index): build a one-source manifest for a work tree (#336)`.

## Task 4: `codecite index` with no corpus

Files: `crates/codecite/src/main.rs`, `crates/codecite-core/src/store/corpora.rs`,
`crates/codecite/tests/index.rs`.

1. Tests first (`crates/codecite/tests/index.rs`, end to end with a
   temporary `XDG_DATA_HOME`):
   - a fresh repository with one commit and no manifest: `codecite index`
     from a subdirectory prints ``indexed corpus `<dir>` into <path>``, the
     file exists, and `codecite search <dir> <word>` finds a committed file;
   - running it again reindexes the same corpus (same root is not a
     collision);
   - `.codecite.toml` with `name` and `exclude` names the corpus and skips
     the excluded file; an unknown key fails naming it;
   - a second repository whose root has the same directory name (another
     parent directory) is refused, saying to set `name` in `.codecite.toml`,
     and the first corpus is untouched; so is a name a manifest corpus
     already uses;
   - a worktree of the first repository indexes into a corpus named after
     the worktree's directory, and the main checkout's corpus keeps its root;
     a worktree whose directory has the main checkout's name indexes into
     `<name>-<hash>`, again on a second run, with a note on stderr;
   - a repository with a submodule: the parent's corpus has no file from the
     submodule, and `codecite index` inside the submodule builds the
     submodule's own corpus;
   - a bare repository fails saying there is no work tree; a non-repository
     directory fails saying what to do;
   - `.codecite.toml` with `scip` fails naming per-user config;
   - unit test in `main.rs`: `index` parses with no corpus, `--manifest`
     and `--print-hashes` without a corpus are clap errors, and the old
     forms still parse.
2. CLI: `corpus: Option<String>`, `--manifest` and `--print-hashes`
   `requires = "corpus"`; help examples add `codecite index` first. Split
   `index` into `index_manifest` (today's body) and `index_repo`, sharing a
   `run_index(manifest, from: IndexFrom)`, where `enum IndexFrom { Manifest(&Path),
   WorkTree(&Path) }` says where the run came from. It opens the store under
   the index lock, runs the collision check for a work tree, runs
   `index_corpus` with the manifest path (or `None`), and prints the summary.
   - Learn: `Option<String>` on a clap positional makes it optional, and
     `requires` ties a flag to it, so clap writes the error message.
3. `index_repo`: `RepoCorpus::discover(current_dir)`, `check_corpus_name`,
   a note when the name came from `.codecite.toml` or a worktree hash, then
   `run_index`. The collision check runs on the store `run_index` opened,
   under the index lock, and reads `local_roots`, `all_source_names`,
   `source_count` and `manifest_path`. It passes only an empty corpus, or
   one holding exactly one source, this root, named after the corpus, with
   no manifest path. Message: ``corpus `<name>` already holds <what>; set
   `name` in <root>/.codecite.toml to index this repository under another
   name``, with repository-chosen text escaped.
4. Core: `Store::publish_run` takes the manifest path and writes or
   forgets it in the run's transaction (tests in `run.rs` and `corpora.rs`),
   so a corpus never keeps a stale manifest path, and a failed run leaves
   the old one.
5. Run the real CLI against a scratch repository and this worktree, and one
   adversarial path (a `.codecite.toml` that is a FIFO or a directory).
6. Commit: `feat(cli): index the current repository without a manifest
   (#336)`.

## Task 5: docs and gates

Files: `docs/usage.md`, `docs/design.md`, `README.md` (when it shows the
first index command).

1. `docs/usage.md`: Build a corpus leads with "Index a repository": `cd` into
   the repository, `codecite index`, what it prints, the corpus name rule,
   worktrees and submodules, and a `.codecite.toml` table (`name`, `include`,
   `exclude`, `[roles]`; `scip` is refused, with why). The manifest sections
   follow as the way to pin git and document sources.
2. `docs/design.md`: the index-run description and the module list name the
   `repo` module; the SCIP decision row says the opt-in is per-user config
   that a repository can't set (#236); the `.codecite.toml` row lists its
   fields.
3. Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets
   --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo deny
   check`.
4. History benchmark: the change adds an indexing entry point but leaves
   chunking, search and ranking alone; run `evals/history/run.sh` on a
   release build anyway (the CLI's output changed) and commit
   `evals/history/results/`; every repository's pooled `codecite` rows must
   equal the base's.
5. Commit: `docs: lead Build a corpus with indexing without a manifest
   (#336)`, and `test(history): rerun the history benchmark for indexing
   without a manifest (#336)`.
