# embedding assist latency

Whether `codecite assist` (and the hook, which runs the same code in a
fresh process, so timing `assist` times it) may use the dense path. The rule: it does only if
the model's load plus one query embedding is under 500 ms at p90; otherwise
assist stays BM25.

## Results

Fresh process per call, as the hook runs it, over the 40 describe queries
of identity-model (`evals/describe/identity-model/queries.toml`) as grep
patterns, the corpus indexed with embeddings fused with BM25 (then
`--embeddings`, now `retrieval = "hybrid"`; 9,910 chunks). Release
builds, 22 CPUs, Linux 6.8.

| Call | p50 ms | p90 ms | max ms |
| --- | ---: | ---: | ---: |
| `assist`, BM25 only | 15 | 19 | 21 |
| `assist`, dense path | 285 | 300 | 318 |
| model load + query embedding | 260 | 276 | 289 |

(One run per query, load average 5.4 before and 4.9 after. A second run,
fastest of three per query, at load 9.7 before and 5.4 after, gave
12/16, 276/287 and 252/267 ms.)

**Decision: the dense path stays on in assist.** 276 ms at p90 is a little
over half the 500 ms bound, so the gate passes and `assist` (and the hook's
post-tool-use search) pass the lazily loaded query model to
`Store::search_with_model`, as `codecite search` does. A corpus without
vectors, or embedded with another model, never loads it; a model that
can't load, or isn't fully cached (assist and the hook never download it), leaves the call BM25, with a note on stderr only when `CODECITE_HOOK_DEBUG` is set. The dense path costs
about 0.27 s a call over BM25's 15 ms, almost all of it the model.

## Method

`measure.py` runs, per query, `codecite assist identity-model --tool grep`
with the query as the pattern, from a binary built with the `embeddings`
feature (dense) and one built without (BM25, which has no model code), and
`codecite-embed`'s `probe` example with `CODECITE_PROBE_QUERY` set to the
query (model load from the cache, then one query embedding). Each is a new
process, wall time from the parent. Nothing is piped on stdin.

```text
cargo build --release --locked -p codecite --features codecite/embeddings
cargo build --release --locked -p codecite --target-dir <scratch>/target-plain
cargo build --release --locked -p codecite-embed --example probe
# in a clone of identity-model at the commit in evals/history/identity-model/manifest.toml
echo 'retrieval = "hybrid"' > .codecite.toml
XDG_DATA_HOME=<scratch>/data codecite index     # about 19 minutes
XDG_DATA_HOME=<scratch>/data python3 -I experiments/embedding-assist-latency/measure.py \
  <dense codecite> <plain codecite> <probe> identity-model <runs> <queries.toml>
```

The corpus is a work tree named `identity-model`, indexed on this machine;
the probe's model cache is `~/.cache/codecite/models`, as the CLI's.

## Machine and load

22-CPU Linux 6.8 workstation, shared: other work ran, so load averages are
listed above rather than idle. The p90 has a 1.8x margin to the bound; a
machine with fewer cores or a cold disk cache should be re-measured with
this script.
