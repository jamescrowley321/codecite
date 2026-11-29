# The spec corpora before and after the codecite-spec move

#191 moved the spec layer out of `codecite-core` into `codecite-spec`, used
only for document sources with `adapter = "spec"`. This check shows the move
changed nothing a user sees: the base (`perf/phase1-candidate-reads` at
0529fbf) and the branch each index `corpora/identity.toml` (every document
source with the adapter on the branch, none on the base) and a small guidance
fixture into their own data directory, and `compare.py` compares them.

## Result

Every stored chunk of both corpora (path, kind, number, anchor, title, lines,
strength and text; 13,425 for identity, 3 for the fixture) is identical, and
so is the `--json` output of eleven fixed calls: `read` of a written RFC form,
an alias with a step and a spec URL; `cite` of an alias and of a superseded
version; `cite check` over a file with a Markdown link, a superseded pin and
an unresolved citation; `requirements` by citation and by topic; `diff` of
Back-Channel Logout's two versions; and `context` and `read` of a guidance
rule. Only `indexed_at` differs, so it is masked. `results/` holds the
branch's outputs and `summary.md` the table.

## Re-run

```sh
cargo build --release --locked -p codecite        # in each checkout
W=/var/tmp/spec-crate/run
uv run experiments/spec-crate/compare.py index --side base   --bin <base>/target/release/codecite   --checkout <base>   --work $W
uv run experiments/spec-crate/compare.py index --side branch --bin <branch>/target/release/codecite --checkout <branch> --work $W
uv run experiments/spec-crate/compare.py dump  --side base   --bin ... --checkout <base>   --work $W
uv run experiments/spec-crate/compare.py dump  --side branch --bin ... --checkout <branch> --work $W
uv run experiments/spec-crate/compare.py diff --work $W --out experiments/spec-crate/results
```

Indexing identity needs a checkout of identity-model at `~/repos/auth/identity-model`
and fetches its documents into `~/.cache/codecite` on the first run.
