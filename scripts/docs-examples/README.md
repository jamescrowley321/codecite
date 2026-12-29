# Docs examples

Every command example in the README, the usage guide, How it works and the
landing page is real output from this harness. It indexes four corpora, runs
each command in `examples.toml`, and writes what it printed to `output/`.
A doc block marked with `<!-- example: <name> -->` must equal
`output/<name>.txt` exactly, and `check` says when one doesn't.

| Corpus | Source | Pin |
| --- | --- | --- |
| `linux` | a clean checkout of Linux, `~/repos/linux` by default, read only | `7d0a66e4bb90`, #255's |
| `ripgrep` | cloned into the run directory, with a `rust-analyzer scip` index beside it | `669cb4c755db`, tag 16.0.0 |
| `codecite` | this repository, cloned into the run directory | `18975fee4cce` |
| `shop` | the demo repository in `shop/`, copied into the run directory and committed with a fixed date | its own files |

The `codegraph` examples index nothing: they read the CodeGraph index already in
a clean Keycloak checkout at `d0284ffeb094`, `~/repos/keycloak` by default
(`run --keycloak`).

## Run it

By hand, never in CI. It needs about 3 GB under `~/.cache/codecite-docs-examples/`,
the Rust toolchain with `rust-analyzer`, `git` and network access to clone
ripgrep. Indexing Linux takes about four minutes.

```sh
cd scripts/docs-examples
uv run docs_examples.py build    # builds target/release/codecite, clones, indexes
uv run docs_examples.py run      # writes output/ and website/src/data/examples.json
uv run docs_examples.py check    # every marked doc block against output/
uv run pytest -q
```

`build` always builds the release binary first and indexes each corpus from
scratch, so the index examples show a fresh run. It refuses a Linux checkout
that isn't at the pin or isn't clean, and never changes it.

Every codecite call sets `XDG_DATA_HOME` and `XDG_CACHE_HOME` inside the run
directory, so the harness never reads the default data directory. Before
anything is written, the run directory's data path becomes `~/.local/share`,
and any output still holding `/home/`, `/tmp/` or the run directory fails the
run. An example may name only the corpora `linux`, `ripgrep`, `codecite` and `shop`, or `keycloak` for
a `codegraph` command.

## Add an example

Add an entry to `examples.toml`:

```toml
[[example]]
name = "def-vfs-read"          # the output file and the doc marker
corpus = "linux"               # linux, ripgrep, codecite, shop or keycloak
argv = ["def", "linux", "vfs_read"]
max_lines = 6                  # optional: keep this many lines, then `…`
exit = 1                       # optional: the exit code it must end with, 0 by default
```

`tool = "rg"` runs ripgrep in the corpus's checkout instead of codecite.
`from = "<example>:first_citation"` puts the first citation that example
printed wherever `argv` says `{citation}`. Then run `run`, paste the output
under a marker in the doc, and run `check`.

`output/numbers.json` holds the numbers the docs quote: the Linux corpus's
files, chunks, definitions, index seconds and database bytes, and the line
count of `rg -n vfs_read` on the checkout. Search times are not measured
here: the docs take them from
`experiments/search-speed` (`uv run search-speed docs`).
