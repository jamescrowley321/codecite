# Cold start: what the binary reads before a query (#353)

What a cold `codecite def` pages in from the binary itself, and which release-profile
settings make that less. The page cache can't be dropped without root, but one file's pages
can: `posix_fadvise(DONTNEED)` evicts the binary, so the next run reads it from disk as a
cold start does. libc, the corpus and the checkout stay cached, so this isolates the
binary's share. The true cold run (every cache dropped) is the cli-vs-rg harness's.

    uv run experiments/cold-start/cold_start.py compare BIN... [--runs N] [--arg def --arg Store]
    uv run experiments/cold-start/cold_start.py pages BIN [--arg def --arg Store]

Run from inside an indexed checkout. `compare` runs the binaries interleaved, binary-cold
then warm, and reports p50 wall time, major and minor faults and the bytes of the binary
read from disk (`mincore` after the cold run). `pages` splits one cold run's reads by ELF
section.

## Setup

Intel Core Ultra 9 185H (22 threads), 62 GB, NVMe behind LVM (`read_ahead_kb` 128), Ubuntu
22.04 (glibc 2.35), Rust 1.99.1 linking with rust-lld. Other builds were running, so wall
times carry noise (load 5 to 14); faults and bytes read don't. The corpus is this repository
(14,298 chunks); `def Store` also stats the checkout's 3,289 files for the staleness check,
so its warm time is mostly that, not start.

## Where a cold `def` reads

Baseline binary (34.9 MB): 8.78 MB read in 56 major faults.

| Section | Size | Read |
| --- | --- | --- |
| `.text` | 11.0 MB | 4.85 MB (46%) |
| `.rela.dyn` | 1.24 MB | 1.19 MB (all) |
| `.data.rel.ro` | 0.96 MB | 0.93 MB (all) |
| `.rodata` | 14.9 MB | 0.95 MB (7%) |
| `.gcc_except_table` | 0.58 MB | 0.25 MB |

`--version` alone reads 4.6 MB: 2.1 MB of it is the dynamic loader applying 51,579 relative
relocations before `main`. Packed relative relocations (`-z pack-relative-relocs`) would cut
`.rela.dyn` to a few KB but need glibc 2.36. The rest of `def`'s reads are code spread across
`.text`, 128 KB read around each fault. Nothing before the query is deferrable: `main` parses
arguments, finds the corpus and opens it, and builds no model, logger or regex set on the
way.

## Profiles

`results/compare.txt`, from `compare` on the baseline and the kept profile, p50:

| Command | Profile | Size | Binary-cold | Read | Major faults | Warm | Minor faults |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `def Store` (100 rounds) | baseline | 34.86 MB | 26.50 ms | 8.78 MB | 56 | 10.50 ms | 849 |
| | `codegen-units = 1` | 30.39 MB | 25.39 ms | 8.16 MB | 53 | 10.20 ms | 798 |
| `--version` (60 rounds) | baseline | 34.86 MB | 8.63 ms | 4.60 MB | 20 | 2.61 ms | 428 |
| | `codegen-units = 1` | 30.39 MB | 8.47 ms | 4.31 MB | 18 | 2.44 ms | 382 |

`results/pages.txt` has both binaries' reads by section.

The variants, from earlier interleaved rounds of `def Store` (100 rounds; the first group
stripped so their sizes compare, the second not), at loads from 5 to 14:

| Profile | Size | Binary-cold | Read | Major faults | Warm |
| --- | --- | --- | --- | --- | --- |
| `strip = true` | 30.14 MB | 31.53 ms | 8.72 MB | 56 | 10.91 ms |
| `lto = "thin"` | 30.30 MB | 30.46 ms | 8.79 MB | 54 | 10.30 ms |
| `lto = "fat"`, `codegen-units = 1` | 26.94 MB | 30.83 ms | 8.34 MB | 52 | 9.91 ms |
| same, `panic = "abort"` | 25.91 MB | 30.28 ms | 8.06 MB | 50 | 10.19 ms |
| `codegen-units = 1` | 27.74 MB | 25.83 ms | 7.86 MB | 51 | 10.41 ms |
| baseline, unstripped | 34.86 MB | 28.05 ms | 8.78 MB | 56 | 9.52 ms |
| `codegen-units = 1`, unstripped | 30.39 MB | 26.40 ms | 8.16 MB | 53 | 9.19 ms |
| `codegen-units = 1`, `opt-level = "s"` | 30.33 MB | 21.63 ms | 7.64 MB | 46 | 9.72 ms |

A warm `search staleness check` (40 rounds): 11.40 ms baseline, 11.56 ms
`codegen-units = 1`, 12.05 ms with `opt-level = "s"`.

Wall times move a few milliseconds between rounds with the load; the bytes read and the
faults don't. The gain is small: about 1 to 2 ms of a binary-cold `def`, from 0.6 MB and 3
faults fewer.

- **`codegen-units = 1` is kept.** It reads 0.6 MB less in 3 fewer faults on every cold
  start, runs a warm query no slower and makes the binary 13% smaller. Its cost is build
  time.
- **`opt-level = "s"`** reads least, but a warm `search` is slower and it would slow indexing
  and the embedding model too.
- **Fat LTO** makes the smallest binary, but a cold start no faster than
  `codegen-units = 1`, for a longer build.
- **`panic = "abort"`** changes behaviour: a panicking query would kill `codecite mcp`
  instead of failing the one call, and the LSP client's `Drop` would no longer stop its
  language server on a panic.
- **`strip = true`** changes nothing at start (`.symtab` is never loaded) and would take
  function names out of panic backtraces.

## Build time

Clean `cargo build --release --locked -p codecite`, 8 jobs, alternated: baseline 95.1 and
94.2 s, `codegen-units = 1` 111.1 and 121.2 s (+17 to 28%).
