# Cut cold process start (#353)

Cold `codecite def` on the small history repositories takes 17–18 ms p50 against `git grep`
at 11–15 ms (#347), and most of the gap is process start of a binary of about 30 MB. This
plan measures what a cold start reads and keeps only the release-profile settings that read
less and cost nothing warm.

## How it is measured

The page cache can't be dropped without root, but one file's pages can:
`posix_fadvise(POSIX_FADV_DONTNEED)` on the binary evicts it, so a run right after pages the
binary in from disk as a cold start does. Each variant is run interleaved with the others,
binary-cold then warm, on `codecite def Store` and `codecite --version` against an index of
this repository, and reports:

- wall time, binary-cold and warm (p50);
- major and minor page faults (`getrusage`);
- how much of the binary was read from disk, from `mincore` after the cold run, split by ELF
  section.

The script and results are in `experiments/cold-start/`. The main session reruns the cli-vs-rg harness truly cold (caches dropped) on the five small
history repositories, before and after.

## What a cold `def` reads

On the baseline binary (34.9 MB), a binary-cold `def` reads 8.8 MB of it in 56 major faults:

- `.text`: 4.9 MB of 11 MB. Clap's parser, SQLite, the staleness check and the output are
  spread over the whole section, and each fault reads 128 KB around it.
- Relocations: `.rela.dyn` (1.2 MB, 51,579 relative relocations) is read and `.data.rel.ro`
  (0.96 MB) written by the dynamic loader before `main`. Packed relative relocations
  (`-z pack-relative-relocs`) would shrink the first to a few KB, but need glibc 2.36, and the
  binary runs today on 2.35 (Ubuntu 22.04). Not taken.
- `.rodata`: 1 MB of 15 MB, mostly the tree-sitter grammars' tables, which `def` doesn't
  touch.

Nothing ahead of the query is deferrable: `main` parses arguments, finds the corpus and opens
it; no model, logger or regex set is built on the way. The one duplicate is that finding the
directory's corpus opens its file once before the query opens it again, a few pages already
cached by the second open.

## Profile settings tried

| Setting | Kept | Why |
| --- | --- | --- |
| `codegen-units = 1` | yes | Fewer pages read and faults on a cold start; warm unchanged |
| `lto = "fat"` | no | Smaller binary, but a cold start no faster than `codegen-units = 1`, for a longer build |
| `lto = "thin"` | no | No measurable change alone; with `codegen-units = 1` no better than it |
| `panic = "abort"` | no | Changes behaviour: a panicking MCP query would kill the server instead of failing the call, and the LSP client's `Drop` would no longer stop its server on a panic |
| `strip = true` | no | `.symtab` is never loaded, so start is unchanged; it would only take function names out of panic backtraces |
| `opt-level = "s"` | no | Read least on a cold start, but slower warm (`search`) and it would slow indexing and embedding too |

## Steps

1. Build the baseline and each variant from a clean target dir, timing each build.
2. Compare them interleaved, binary-cold and warm, with faults and bytes read.
3. Set the kept setting in the workspace `[profile.release]`.
4. Check the release workflow (`cargo auditable build --release`) and `cargo deny` are
   unaffected, and run `cargo fmt --check`, `cargo clippy` and `cargo test`.
5. Open the PR with the numbers and the machine; the main session adds the cold cli-vs-rg
   p50s.
