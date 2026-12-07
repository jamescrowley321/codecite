# codecite-embed

The embedding model behind codecite's opt-in embedding index: bge-small-en-v1.5
run on the CPU with [candle](https://github.com/huggingface/candle). It is
built only with codecite's `embeddings` feature; a build without it carries
no model code.

## The pin (#109)

The model is never resolved by name or branch. `MODEL` in `src/model.rs`
fixes the Hugging Face repository, one commit and each file's sha256:

| File | sha256 |
| --- | --- |
| `config.json` | `094f8e891b932f2000c92cfc663bac4c62069f5d8af5b5278c4306aef3084750` |
| `tokenizer.json` | `d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66` |
| `model.safetensors` | `3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad` |

Repository `BAAI/bge-small-en-v1.5`, commit
`5c38ec7c405ec4b44b94cc5a9bb96e735b38267a`; vectors are stored under the
model id `bge-small-en-v1.5@5c38ec7`. The `model.safetensors` hash is the
one Hugging Face's LFS pointer records for that commit.

`load` fetches each file from
`https://huggingface.co/<repo>/resolve/<commit>/<file>` through the fetch
function it is given (codecite passes `codecite_index::download`: a 256 MiB
cap, a timeout, the body hashed while it streams), checks its sha256, and
keeps it at `<cache>/<sha256>/<file>` in directories only the user can read.
A mismatch stops the load naming both hashes and caches nothing. Every load
hashes the cached bytes again; a file that no longer matches, as after a
truncated write, is fetched again. Once the cache is full, loading makes no
request.

## Embedding

- Texts are tokenized with the pinned `tokenizer.json` and truncated to 512
  tokens; an empty text embeds like any other.
- Batches are sorted by length and sized so that the padded batch holds at
  most 2,048 tokens (4 chunks of 512, or many more short ones).
- bge pools by the `[CLS]` token. The vector is L2-normalised and quantised
  to int8 as `round(x * 127)`; `dot` of two vectors is their cosine times
  127².
- Queries, never passages, get bge's prefix `Represent this sentence for
  searching relevant passages: `.

## Cost

Measured on an Intel Core Ultra 9 185H (22 logical CPUs, 62 GiB) on
2026-12-07, release build, on the same 300 chunks of codecite's own corpus
that the spike's `costprobe.py` timed (#411: path, title and text, cut to
2,000 characters). The machine was shared with other work, so each candle run
was followed straight away by the spike's ONNX path (fastembed) at about the
same load:

| Run | Load average | Seconds per 1k chunks |
| --- | ---: | ---: |
| candle | 17 | 170.2 |
| ONNX (spike's fastembed) | 24 | 131.3 |
| candle | 21 | 171.2 |
| ONNX (spike's fastembed) | 28 | 160.8 |

These candle runs used 8,192-token batches; the 2,048 the crate now uses was
no slower (below). candle is 1.1 to 1.3 times the ONNX figure here, inside the plan's 2× limit,
and within the spike's own range (100 to 155 s per 1k across the full run at
load 28 to 46, 242 s per 1k for this sample at load 46). Its int8 vectors
match the spike's ONNX vectors on all 300 chunks at cosine 0.9997 or more
(median 0.9999).

Loading from a warm cache takes about 0.5 s (hashing 127 MiB included); one
query embeds in about 200 ms at load 20, against the spike's 93 ms median.

### Batch size

The token budget per batch was chosen by running the probe on the same 300
chunks at three budgets, back to back, twice round, at load 12 to 18
(`CODECITE_EMBED_BUDGET=<n> probe <cache> texts300.json`; each run is a fresh
process, so its peak includes loading the model):

| Budget (tokens) | Seconds per 1k chunks, rounds 1 and 2 | Peak RSS (`VmHWM`) |
| ---: | ---: | ---: |
| 8,192 | 156.6, 137.7 | 1,247,048 KiB (1.19 GiB) |
| 4,096 | 149.7, 131.9 | 747,376 KiB (730 MiB) |
| 2,048 | 132.6, 125.3 | 455,168 KiB (445 MiB) |

The smallest budget was no slower, so `TOKEN_BUDGET` is 2,048: most of the
memory at 8,192 was the attention of one full batch (16 × 12 heads × 512 ×
512 floats per score tensor).

Peak memory for loading the model and embedding 64 chunks of 512 tokens
(`tests/memory.rs`, release build) is now about 430 MiB (440,268 KiB, against
1,279,188 KiB at 8,192); the test fails past 1.5 times that.

## Tests

The unit tests in `src/model.rs` cover the pin and the cache with a fake
model and need no network. The tests that run the real model are ignored
unless pointed at a filled cache:

    cargo run --release -p codecite-embed --example probe -- ~/.cache/codecite/models
    CODECITE_EMBED_MODEL_DIR=~/.cache/codecite/models \
        cargo test --release -p codecite-embed -- --ignored

`examples/probe.rs` fills the cache over HTTPS on its first run, and given a
JSON array of texts it reports seconds per 1k chunks the way the spike did.
