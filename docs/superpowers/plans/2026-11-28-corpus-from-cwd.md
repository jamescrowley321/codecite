# Take the corpus from the current directory (#337) Implementation Plan

**Goal:** every query command (`search`, `grep`, `def`, `read`, `refs`,
`graph callers|callees`, `context`) takes its query alone and finds the
corpus from the current directory, as `codecite corpora --for .` does. Two
positionals keep today's meaning, so scripts, hooks and evals don't change.

**Architecture:** a new CLI module, `crates/codecite/src/corpus_arg.rs`,
turns a command's positionals into `(corpus, query)`. The split itself is a
pure function that takes two closures, "is this word a corpus?" and "which
corpus indexes the current directory?", so its rules are unit-tested without
a corpus file. The real closures check `<data dir>/<word>.db` and call
`codecite_core::corpora_for_skipping(data_dir, cwd, None)`. Each query command's
`corpus` and query fields become one `Vec` of positionals that clap fills;
`main` (and `graph.rs`) resolve it before opening the store.

**Tech stack:** Rust (clap derive), the existing `codecite-core` corpora
listing.

**Decisions** (#337):

- Only `search` and `grep` join several positionals into one query, as the
  issue's acceptance criteria ask: when the first of two or more isn't a
  known corpus, every positional is the query. `def`, `read`, `refs`,
  `graph` and `context` take one positional (the query, corpus from the
  directory) or two (corpus, then query, exactly as today): a symbol, a
  citation or a path is one word, so a joined one would only ever miss.
- A "known corpus" is a valid corpus name whose file `<data dir>/<name>.db`
  exists. Opening it is left to the command, so an unreadable corpus still
  fails with today's error rather than turning into a query word.
- Several corpora indexing the directory (a submodule inside an indexed
  tree, say) is an error listing them, as the issue says; the command never
  picks the nearest root on its own.
- `cite`, `cite check`, `diff`, `requirements` and `assist` are not in the
  issue and keep their required corpus.
- The `cli-vs-rg` benchmark is not rerun: with a corpus given, the only new
  work is one `stat` of the corpus file. The history benchmark runs as for
  every CLI change.

---

## Task 1: the split rule, pure and unit-tested

Files: `crates/codecite/src/corpus_arg.rs` (new), `crates/codecite/src/main.rs`
(`mod corpus_arg;`).

1. Tests first, in `corpus_arg.rs`'s test module, with closures standing in
   for the data directory:
   - `["retry backoff"]` → the directory's corpus, query `retry backoff`;
   - `["app", "retry backoff"]` where `app` is known → `app`, `retry
     backoff`;
   - joined, `["retry", "backoff"]` where `retry` isn't known → the
     directory's corpus, `retry backoff`;
   - joined, `["app", "retry", "backoff"]` with `app` known → `app`,
     `retry backoff`;
   - not joined, `["app", "Client.connect"]` → `app`, `Client.connect`
     without asking whether `app` is known (today's meaning, today's
     "no corpus" error from the store when it isn't);
   - the directory closure is never called when a known corpus was given
     (pass one that panics);
   - its error propagates when it is called.
2. Implement:

   ```rust
   pub(crate) enum Words { Join, One }
   pub(crate) struct Split<T> { corpus: String, words: Vec<T>, joined: Option<String> }
   pub(crate) fn split<T>(
       words: Vec<T>,
       kind: Words,
       name: impl Fn(&T) -> Option<&str>,
       known: impl Fn(&str) -> bool,
       for_dir: impl FnOnce(Option<&str>) -> anyhow::Result<String>,
   ) -> anyhow::Result<Split<T>>
   ```

   The generic `T` lets `context` keep its `PathBuf` (a path need not be
   UTF-8) while the other commands pass `String`. `for_dir` gets the first
   word when it was tried as a corpus and wasn't one, so its error can say
   so. `joined` is that word when it could name a corpus, so the caller
   prints a note that it joined the query. Callers join the returned words
   with `" "` (search, grep) or take the single one.
   - Learn: `impl Fn(&T) -> Option<String>` in argument position is a
     generic parameter written inline; each call site's closure gets its
     own monomorphized copy, so the test closures cost nothing at run time.
   - Learn: `FnOnce` (not `Fn`) because the directory lookup runs at most
     once; it is the most permissive bound a caller can satisfy.

## Task 2: the real lookups and their errors

Files: `crates/codecite/src/corpus_arg.rs`.

1. Tests first: `for_dir`'s message builder (a pure function taking the
   matching corpus names, the ones that couldn't be read, every corpus's
   name, the directory, the command name and the tried word):
   - no match → `no corpus indexes <dir>: run \`codecite index\` here to
     index this repository, or name a corpus (\`codecite corpora\` lists
     them)`; when a first word was tried, prefix ``\`<word>\` is not a
     corpus (known corpora: …), and `` so a misspelt corpus reads clearly;
     corpora that couldn't be read are named (`; could not read a (why)`);
   - several → `several corpora index <dir>: a, b; name one, as in
     \`codecite <command> a ...\``;
   - one → that name.
2. Implement `pub(crate) fn resolve<T>(command: &str, words: Vec<T>, kind:
   Words, name: impl Fn(&T) -> Option<&str>) -> anyhow::Result<(String,
   Vec<T>)>`, which reads `project_dirs()` and `std::env::current_dir()`,
   checks `is_corpus_name(word) && data_dir.join(format!("{word}.db"))
   .is_file()` for a known corpus, and lists matches with
   `codecite_core::corpora_for_skipping(data_dir, &cwd, None)`, which
   also returns the corpora it couldn't read.
   - Learn: `Option::filter` and `then_some` keep the known-corpus check a
     single expression without an `if`.

## Task 3: the commands take the short form

Files: `crates/codecite/src/main.rs`, `crates/codecite/src/graph.rs`,
`crates/codecite/tests/cli.rs`, `crates/codecite/tests/cwd.rs` (new).

1. Tests first, end to end in `tests/cwd.rs` (Linux only, temporary
   `XDG_DATA_HOME`, a repository indexed with `codecite index` as in
   `tests/index.rs`), run from a subdirectory of the tree:
   - `codecite search validate_token` and `codecite search validate token`
     find the definition; `codecite search <corpus> validate_token` still
     does;
   - `codecite grep`, `def`, `read` (a citation from the search), `context`
     each work with the query alone;
   - `refs` and `graph callers` with the symbol alone get as far as the
     store (a corpus without SCIP answers with its usual "needs a SCIP
     index" error, not a corpus error);
   - outside any indexed tree, `codecite search foo` fails naming
     `codecite index`; `codecite search nosuch foo` there says `nosuch` is
     not a corpus; inside an indexed tree it searches `nosuch foo` in the
     tree's corpus with a note on stderr;
   - with the parent tree and its submodule each indexed (as
     `a_submodule_is_its_own_corpus` builds), both roots contain the
     submodule's directory, so `codecite search foo` run there fails
     listing both corpora, and `codecite search <submodule corpus> foo`
     works.
2. Change each command's `corpus` + query fields to one positional `Vec`:
   `#[arg(required = true, num_args = 1.., value_name = "WORDS")]` for
   search and grep, `num_args = 1..=2` for the rest, with
   `override_usage` showing `[CORPUS] <QUERY>` (or `<SYMBOL>`,
   `<CITATION>`, `<PATH>`), and argument docs saying the corpus defaults to
   the one indexing the current directory.
   - Learn: clap can't put an optional positional before a required one,
     so the command collects all positionals into a `Vec` and the program
     decides what the first one is.
3. `main` calls `corpus_arg::resolve` in each arm; `graph::refs` and
   `graph::walk` do the same with their args.
4. Help: the top-level "Start here" lines and every changed command's
   examples lead with the short form and keep one example with a corpus;
   update `the_short_help_says_where_to_start` and the CLI help tests.

## Task 4: docs, gates, real CLI, history benchmark

Files: `docs/usage.md`, `docs/design.md`, `README.md`,
`evals/history/results/`.

1. `docs/usage.md`: the Find and read sections show the short form first,
   with one paragraph on how the corpus is found (one match, none, several,
   and the two-positional rule including the multi-word join).
2. `docs/design.md`: the CLI table's rows for the seven commands show
   `[<corpus>]`, and the CLI section states the rule once.
3. `README.md`: the quick start and the commands table use the short form.
4. Gates: `cargo fmt --check`, clippy with `-D warnings`, `cargo test
   --workspace --locked`, `cargo deny check`.
5. Real CLI on this worktree after `codecite index`: the short form for
   each command from a subdirectory, a two-positional call, a misspelt
   corpus, and a directory outside every corpus.
6. History benchmark: release build, `evals/history/run.sh`, compare the
   pooled `codecite` rows with `origin/feat/index-without-manifest`'s
   scorecard, commit `evals/history/results/`.
