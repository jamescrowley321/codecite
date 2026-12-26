# Tests inside a source file rank as tests (#528)

## Problem

Search weights a match by its document's role, read from the path: a test
file's chunks count 0.4 of a source file's (#88). A Rust `#[test]` function
lives in the file it tests, so its chunks rank as source, and a test that
repeats the query's words outranks the function it tests.

## Approach

Reuse the role and its weight; add no knob.

- **Chunker** (`crates/codecite-index/src/chunk/code.rs`). The syntax tree
  says which lines are test code. `Chunk` gains `test: bool`, set on every
  chunk whose lines all lie inside one test span, windows included.
  - Rust: `rust.scm` captures every attribute. An item is test code when an
    attribute on it is a test attribute (last path segment `test`, `rstest`,
    `test_case`, `quickcheck`, `proptest`, `wasm_bindgen_test`) or a `cfg`
    that cannot hold without `test` (`test`, `all(…)` with such a part,
    `any(…)` of only such parts). `#![cfg(test)]` marks its module or file.
    The span starts where the item's chunk does, at its doc comments.
  - Java: a method with `@Test`, `@ParameterizedTest`, `@RepeatedTest`,
    `@TestFactory` or `@TestTemplate`.
  - C#: a method or class with `[Fact]`, `[Theory]`, `[Test]`, `[TestCase]`,
    `[TestMethod]`, `[DataTestMethod]`, `[TestClass]` or `[TestFixture]`.
  - Left with their file's role, because the syntax cannot tell them from
    library code or the grammar query does not reach them: Python `def
    test_*` and `unittest.TestCase` classes outside a test file, JavaScript
    and TypeScript `describe`/`it`/`test` calls and `import.meta.vitest`
    blocks, C test macros. Go tests only compile from `_test.go` files, which
    the path already classifies.
- **Store** (`crates/codecite-core`). Migration 22 adds `chunk.role` and
  `chunk.role_weight`, NULL for a chunk with its document's role. The write
  path stores `test` and `Role::Test.weight()` for a marked chunk. Phase 1
  multiplies by `coalesce(c.role_weight, d.role_weight)` and the fetch
  reports `coalesce(c.role, d.role)`: columns of rows both statements read
  already, so no query gains a statement. The migration is read-compatible:
  a file opened below version 22 runs the same statements with the
  document's columns, chosen once at the open.
- `CHUNKER_VERSION` 11, so an index run stores the marks for files that did
  not change.
- `grep`, `def` and `refs` keep the file's role.

## Tests

- Chunker: the Rust forms above and the `cfg` predicates; a window that
  reaches into a test module; Java and C#; Python and Go mark nothing.
- Store: the same text in a source chunk, an in-file test and a test file
  ranks source first and the two tests alike; a test's name still finds it
  first; the pre-cut agrees with the full statement; a version 21 file
  still answers, by document roles.
- Index: a Rust file with a `#[test]` indexes into a `test` result.

## Docs

`docs/how-it-works.md`, `docs/design.md`, `docs/reference/manifest.md`,
`docs/reference/queries.md`, `docs/usage.md`.
