//! Chunking: splits a file into the spans that search returns. Code in a
//! supported language splits at definitions with tree-sitter, Markdown and
//! HTML at headings, and everything else into 60-line windows.

mod code;
mod text;

pub use code::ChunkerError;
pub use codecite_core::Language;
pub(crate) use text::{Heading, Lines, markdown_headings, sections, sections_at};

/// The version of the chunker's output. Raise it whenever the same file
/// splits into different chunks, so each index run records which chunker
/// wrote the corpus. Prerelease builds used 4–6 for earlier C typedef behavior;
/// 8 adds class properties holding a function, prototype methods, C
/// function-like macros and file-scope tables, and drops methods of unnamed
/// object literals; 9 leaves nested definitions inside their parent once a
/// file's chunks pass [`CHUNK_BYTES_FACTOR`] times its size; 10 keeps the
/// body of an older RFC's section whose heading wraps onto a second line, and
/// splits the appendices an xml2rfc v3 page anchors as `section-appendix.a`;
/// 11 changes a spec page's text: a definition is indented under its term,
/// a table row's cells are apart by ` | `, and an OpenID page's link to a
/// bibliography entry no longer carries the entry; 12 marks the chunks that
/// are test code inside a source file ([`Chunk::test`]), which splits no
/// file differently but stores a role with those chunks; 13 parses C# with
/// tree-sitter-c-sharp 0.25, which reads only the first branch of an `#if`.
pub const CHUNKER_VERSION: u32 = 13;

/// The longest window, in lines.
pub const WINDOW_LINES: u32 = 60;

/// What a chunk covers, stored in `chunk.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChunkKind {
    /// A function or method.
    Function,
    /// A class, struct, enum, trait or interface.
    Class,
    /// A top-level variable or constant.
    Variable,
    /// A type alias.
    TypeAlias,
    /// A Markdown or HTML heading and the text under it.
    Section,
    /// A run of at most [`WINDOW_LINES`] lines.
    Window,
}

impl ChunkKind {
    /// The value stored in `chunk.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Class => "class",
            Self::Variable => "variable",
            Self::TypeAlias => "type_alias",
            Self::Section => "section",
            Self::Window => "window",
        }
    }
}

/// What kind of definition a symbol is, stored in `symbol.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// A free function.
    Function,
    /// A function inside a class, struct, trait, interface or `impl` block.
    Method,
    /// A class or record.
    Class,
    /// A struct or union.
    Struct,
    /// An enum.
    Enum,
    /// A trait.
    Trait,
    /// An interface.
    Interface,
    /// A top-level variable or constant: Python `NAME = ...`, a TypeScript
    /// or JavaScript `const`, a Rust `const` or `static`, a Go `const` or
    /// `var`.
    Variable,
    /// A type alias: Python `type NAME = ...`, TypeScript and Rust `type`,
    /// and a Go type that is neither a struct nor an interface. A Python
    /// alias assigned like a variable (`CurrentUser = Annotated[...]`) is a
    /// [`SymbolKind::Variable`].
    TypeAlias,
}

impl SymbolKind {
    /// The value stored in `symbol.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Method => "method",
            Self::Class => "class",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Interface => "interface",
            Self::Variable => "variable",
            Self::TypeAlias => "type_alias",
        }
    }
}

/// A definition found by tree-sitter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The name as written, e.g. `validate`.
    pub name: String,
    /// What kind of definition it is.
    pub kind: SymbolKind,
    /// The SCIP descriptors inside the file, e.g. `Client#validate().`.
    pub descriptor: String,
}

impl Symbol {
    /// The SCIP-shaped ID for this symbol in `path` of the source named
    /// `source`: `codecite . <source> . <path segments>/<descriptor>`.
    pub fn scip_id(&self, source: &str, path: &str) -> String {
        let mut id = format!("codecite . {} . ", source.replace(' ', "  "));
        for segment in path.split('/') {
            id.push_str(&code::escape_name(segment));
            id.push('/');
        }
        id.push_str(&self.descriptor);
        id
    }
}

/// One span of a file, borrowing its text from the file's contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk<'a> {
    /// What the chunk covers.
    pub kind: ChunkKind,
    /// The first line, counting from 1.
    pub start_line: u32,
    /// The last line, inclusive.
    pub end_line: u32,
    /// The chunk's lines, without the final newline.
    pub text: &'a str,
    /// The definition, for a function or class chunk.
    pub symbol: Option<Symbol>,
    /// The heading text, for a section chunk.
    pub title: Option<String>,
    /// The heading's GitHub-style anchor, for a section chunk.
    pub anchor: Option<String>,
    /// Whether the chunk is test code inside its file, whatever the file's
    /// path says: every line of it is inside a Rust item under
    /// `#[cfg(test)]` or a test attribute (`#[test]`, `#[tokio::test]`,
    /// `#[rstest]`, …), a Java method with a test annotation (`@Test`, …)
    /// or a C# method or class with a test attribute (`[Fact]`, `[Test]`,
    /// `[TestClass]`, …). Search ranks it as it ranks a test file's chunk.
    pub test: bool,
}

/// Splits files into chunks. Holds a parser and the compiled queries, so
/// build one and reuse it for every file.
pub struct Chunker {
    code: code::CodeChunker,
}

impl Chunker {
    /// Compiles the tree-sitter query of every supported language.
    pub fn new() -> Result<Self, ChunkerError> {
        Ok(Self {
            code: code::CodeChunker::new()?,
        })
    }

    /// A chunker that splits as this one does, with its own parser and
    /// this one's compiled queries, so another thread can chunk with it
    /// without compiling them again.
    pub fn fork(&self) -> Self {
        Self {
            code: self.code.fork(),
        }
    }

    /// Splits `text`, the contents of `path`, into chunks ordered by start
    /// line, then longest first. Lines outside every definition and every
    /// section, which is every line in a file of another language, become
    /// windows.
    pub fn chunk<'a>(&mut self, path: &str, text: &'a str) -> Vec<Chunk<'a>> {
        self.chunk_file(path, text).chunks
    }

    /// [`Chunker::chunk`], plus whether any nested definition stayed inside
    /// its parent because the chunks' text would have passed
    /// [`CHUNK_BYTES_FACTOR`] times the file's size.
    pub fn chunk_file<'a>(&mut self, path: &str, text: &'a str) -> Chunks<'a> {
        let lines = text::Lines::new(text);
        let (chunks, flattened, tests) = match Language::detect(path, text) {
            Some(Language::Markdown) => (text::sections(&lines), false, None),
            Some(Language::Html) => (text::html_sections(&lines), false, None),
            Some(language) => {
                let (chunks, flattened, tests) = self.code.chunk(language, &lines);
                (chunks, flattened, Some(tests))
            }
            None => (Vec::new(), false, None),
        };
        let mut chunks = with_windows(&lines, chunks);
        // After the windows, so the lines between a test module's tests
        // are marked with them.
        if let Some(tests) = tests {
            tests.mark(&mut chunks);
        }
        Chunks { chunks, flattened }
    }
}

/// How many times its file's size a code file's chunks may hold between
/// them. Nested chunks repeat their parent's text, so a minified bundle of
/// deeply nested functions on a few long lines would otherwise store the
/// file once per function.
pub const CHUNK_BYTES_FACTOR: usize = 4;

/// What [`Chunker::chunk_file`] gives: the chunks, and whether the
/// chunk-byte cap folded any nested definition into its parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunks<'a> {
    /// The chunks, ordered as [`Chunker::chunk`] orders them.
    pub chunks: Vec<Chunk<'a>>,
    /// Whether a nested definition was left inside its parent because of
    /// [`CHUNK_BYTES_FACTOR`].
    pub flattened: bool,
}

/// `chunks` plus a window over every run of lines no chunk covers, ordered
/// by start line, then longest first.
pub(crate) fn with_windows<'a>(lines: &Lines<'a>, mut chunks: Vec<Chunk<'a>>) -> Vec<Chunk<'a>> {
    let mut covered = vec![false; lines.len()];
    for c in &chunks {
        covered[c.start_line as usize - 1..c.end_line as usize].fill(true);
    }
    chunks.extend(text::windows(lines, &covered));
    chunks.sort_by_key(|c| (c.start_line, std::cmp::Reverse(c.end_line)));
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each chunk as (kind, start, end, symbol descriptor or section title).
    fn outline(path: &str, text: &str) -> Vec<(&'static str, u32, u32, String)> {
        let mut chunker = Chunker::new().unwrap();
        chunker
            .chunk(path, text)
            .into_iter()
            .map(|c| {
                let label = match (&c.symbol, &c.title) {
                    (Some(s), _) => s.descriptor.clone(),
                    (None, Some(t)) => t.clone(),
                    (None, None) => String::new(),
                };
                (c.kind.as_str(), c.start_line, c.end_line, label)
            })
            .collect()
    }

    fn expect(rows: &[(&'static str, u32, u32, &str)]) -> Vec<(&'static str, u32, u32, String)> {
        rows.iter()
            .map(|&(k, s, e, l)| (k, s, e, l.to_string()))
            .collect()
    }

    #[test]
    fn a_fork_splits_every_language_as_its_parent_does() {
        let files = [
            (
                "lib.rs",
                "pub struct Client;\nimpl Client {\n    pub fn get(&self) {}\n}\n",
            ),
            (
                "app.py",
                "class Handler:\n    def handle(self):\n        return 1\n",
            ),
            ("main.go", "package main\n\nfunc Run() {}\n"),
            ("io.c", "int read_all(void) { return 0; }\n"),
            ("app.ts", "export class Box { open(): void {} }\n"),
            ("README.md", "# Title\n\nText.\n"),
            ("notes.txt", "plain\n"),
        ];
        let mut parent = Chunker::new().unwrap();
        let mut fork = parent.fork();
        for (path, text) in files {
            let ours = fork.chunk_file(path, text);
            assert_eq!(ours, parent.chunk_file(path, text), "{path}");
            assert!(!ours.chunks.is_empty(), "{path}");
        }
        // Forks run on other threads.
        let mut sent = parent.fork();
        let chunks = std::thread::spawn(move || sent.chunk("lib.rs", "fn f() {}\n").len())
            .join()
            .unwrap();
        assert_eq!(chunks, 1);
    }

    #[test]
    fn markdown_splits_at_headings_and_windows_the_intro() {
        let text = "Intro.\n\n# Title\nText.\n\n## Use\nRun it.\n";
        assert_eq!(
            outline("README.md", text),
            expect(&[
                ("window", 1, 1, ""),
                ("section", 3, 4, "Title"),
                ("section", 6, 7, "Use"),
            ])
        );
    }

    #[test]
    fn markdown_without_headings_and_other_text_fall_back_to_windows() {
        let text: String = (1..=61).map(|i| format!("line {i}\n")).collect();
        let want = expect(&[("window", 1, 60, ""), ("window", 61, 61, "")]);
        assert_eq!(outline("notes.md", &text), want);
        assert_eq!(outline("notes.txt", &text), want);
    }

    #[test]
    fn html_splits_at_heading_tags_and_windows_the_head() {
        let text = "<html>\n<head><title>Guide</title></head>\n<body>\n<h1>Guide</h1>\n<p>Text.</p>\n<h2>Use</h2>\n<p>Run it.</p>\n</body>\n</html>\n";
        assert_eq!(
            outline("docs/guide.html", text),
            expect(&[
                ("window", 1, 3, ""),
                ("section", 4, 5, "Guide"),
                ("section", 6, 9, "Use"),
            ])
        );
    }

    #[test]
    fn every_query_compiles() {
        Chunker::new().unwrap();
    }

    #[test]
    fn rust_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.rs");
        assert_eq!(
            outline("src/sample.rs", text),
            expect(&[
                ("window", 1, 3, ""),
                ("class", 5, 8, "Client#"),
                ("class", 10, 18, ""),
                ("function", 11, 13, "Client#new()."),
                ("function", 15, 17, "Client#validate()."),
                ("class", 20, 24, ""),
                ("function", 21, 23, "Client#fmt()."),
                ("class", 26, 29, "Grant#"),
                ("class", 31, 33, "Verifier#"),
                ("function", 32, 32, "Verifier#verify()."),
                ("function", 35, 40, "helper()."),
                ("function", 36, 38, "helper().inner()."),
            ])
        );
    }

    /// The chunks marked as test code, as (start, end, descriptor).
    fn test_chunks(path: &str, text: &str) -> Vec<(u32, u32, String)> {
        let mut chunker = Chunker::new().unwrap();
        chunker
            .chunk(path, text)
            .into_iter()
            .filter(|c| c.test)
            .map(|c| {
                let label = c.symbol.map(|s| s.descriptor).unwrap_or_default();
                (c.start_line, c.end_line, label)
            })
            .collect()
    }

    fn spans(rows: &[(u32, u32, &str)]) -> Vec<(u32, u32, String)> {
        rows.iter()
            .map(|&(s, e, l)| (s, e, l.to_string()))
            .collect()
    }

    #[test]
    fn rust_tests_inside_a_source_file_are_marked() {
        let text = r#"use std::fmt;

/// Checks the nonce.
pub fn validate(nonce: &str) -> bool {
    !nonce.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "n";

    fn helper() -> &'static str {
        NONCE
    }

    /// The nonce is checked.
    #[test]
    fn validate_checks_the_nonce() {
        assert!(validate(helper()));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn validate_is_async_safe() {
        assert!(validate("n"));
    }
}

#[rstest]
// between the attribute and the item
#[case("a")]
fn validate_cases(#[case] nonce: &str) {
    assert!(validate(nonce));
}

#[cfg(all(test, feature = "slow"))]
fn only_in_tests() {}

#[cfg(any(test, feature = "testing"))]
pub fn test_support() {}

#[cfg(not(test))]
fn never_in_tests() {}

#[cfg_attr(test, derive(Debug))]
pub struct Token;

#[test_case::test_case(1 ; "one")]
fn numbered(n: u32) {
    assert_eq!(n, 1);
}
"#;
        assert_eq!(
            test_chunks("src/validate.rs", text),
            spans(&[
                // `#[cfg(test)] mod tests {` and `use super::*;`.
                (8, 10, ""),
                (12, 12, "NONCE."),
                (14, 16, "helper()."),
                (18, 22, "validate_checks_the_nonce()."),
                (24, 28, "validate_is_async_safe()."),
                // `#[rstest]` and the comment that parts it from the item.
                (31, 32, ""),
                (33, 36, "validate_cases()."),
                (38, 39, "only_in_tests()."),
                (50, 53, "numbered()."),
            ])
        );
        // Marking changes no chunk's lines: the file splits as it did.
        let lines: Vec<(u32, u32)> = outline("src/validate.rs", text)
            .iter()
            .map(|c| (c.1, c.2))
            .collect();
        assert!(
            lines.contains(&(3, 6)) && lines.contains(&(41, 42)),
            "{lines:?}"
        );
    }

    #[test]
    fn a_rust_inner_cfg_test_marks_its_module_or_file() {
        let module = "fn lib() {}\n\nmod tests {\n    #![cfg(test)]\n\n    fn check() {}\n}\n";
        assert_eq!(
            test_chunks("src/lib.rs", module),
            spans(&[(3, 4, ""), (6, 6, "check().")])
        );
        let file = "#![cfg(test)]\n\nfn check() {}\n\nfn other() {}\n";
        assert_eq!(
            test_chunks("src/checks.rs", file),
            spans(&[(1, 1, ""), (3, 3, "check()."), (5, 5, "other().")])
        );
        // `#![cfg(test)]` in a function's body marks nothing.
        let body = "fn lib() {\n    #![cfg(test)]\n}\n";
        assert_eq!(test_chunks("src/lib.rs", body), spans(&[]));
    }

    #[test]
    fn stacked_test_attributes_are_found_in_one_pass() {
        // 125,000 `#[test]` lines over one function, about 1 MB. Looking
        // for each attribute's item from the attribute walks the siblings
        // once per attribute, which took minutes here; one pass over them
        // takes well under a second. The limit is generous because the
        // machine may be busy.
        let attributes = 125_000;
        let text = "#[test]\n".repeat(attributes) + "fn f() {}\n";
        let mut chunker = Chunker::new().unwrap();
        let started = std::time::Instant::now();
        let chunks = chunker.chunk("src/stacked.rs", &text);
        let elapsed = started.elapsed();
        let function = chunks
            .iter()
            .find(|c| c.kind == ChunkKind::Function)
            .unwrap();
        assert!(function.test);
        assert_eq!(function.end_line, attributes as u32 + 1);
        assert!(chunks.iter().all(|c| c.test), "every line is the test's");
        assert!(elapsed < std::time::Duration::from_secs(30), "{elapsed:?}");
    }

    #[test]
    fn a_test_module_in_another_file_marks_only_its_declaration() {
        // The module's body is in `tests.rs`, which is split on its own
        // and has nothing in it that says it is a test module: its role
        // is its path's, as the docs say.
        let declared = "pub fn lib() {}\n\n#[cfg(test)]\nmod tests;\n";
        assert_eq!(test_chunks("src/lib.rs", declared), spans(&[(3, 4, "")]));
        let body = "use super::*;\n\nfn helper() {}\n\nfn check() {\n    helper();\n}\n";
        assert_eq!(test_chunks("src/tests.rs", body), spans(&[]));
        assert_eq!(
            codecite_core::Role::of("src/tests.rs", "git").as_str(),
            "source"
        );
        assert_eq!(
            codecite_core::Role::of("src/tests/mod.rs", "git").as_str(),
            "test"
        );
    }

    #[test]
    fn test_spans_start_where_the_items_chunk_does() {
        // A doc comment that ends a line of code belongs to that code, and
        // a blank line parts a doc comment from the attribute below it:
        // the one pass reads both as the chunker does from the item up.
        let text = "fn a() {} /// trails\n#[test]\nfn t1() {}\n\n/// Apart.\n\n\
                    #[test]\nfn t2() {}\n\n/// Joined.\n#[test]\nfn t3() {}\n";
        assert_eq!(
            test_chunks("src/lib.rs", text),
            spans(&[(2, 3, "t1()."), (7, 8, "t2()."), (10, 12, "t3().")])
        );
        // Two test items one after the other are one run of test code:
        // the window that crosses from the first into the second's
        // opening lines is all test code, and is marked.
        let touching = "#[cfg(test)]\nuse std::fmt;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        assert_eq!(
            test_chunks("src/lib.rs", touching),
            spans(&[(1, 4, ""), (5, 6, "t().")])
        );
        // A test nested in a function that is not one, and a statement
        // under `cfg(test)`, which holds no chunk.
        let nested =
            "fn outer() {\n    #[cfg(test)]\n    let x = 1;\n\n    #[test]\n    fn inner() {}\n}\n";
        assert_eq!(
            test_chunks("src/lib.rs", nested),
            spans(&[(5, 6, "outer().inner().")])
        );
        // Marked items inside a marked module add nothing, and an
        // attribute with no item below it marks nothing.
        let dangling = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n    #[test]\n}\n";
        assert_eq!(
            test_chunks("src/lib.rs", dangling),
            spans(&[(1, 2, ""), (3, 4, "t()."), (5, 5, "")])
        );
    }

    #[test]
    fn a_window_reaching_into_a_test_module_is_not_a_test() {
        // Lines 1 to 3 are one window: line 1 is library code.
        let text = "use std::fmt;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
        assert_eq!(test_chunks("src/lib.rs", text), spans(&[(4, 5, "t().")]));
    }

    #[test]
    fn cfg_predicates_that_need_test() {
        use super::code::cfg_needs_test;
        for yes in [
            "test",
            " test ",
            "all(test, unix)",
            "all(unix, all(feature = \"a,b)\", test))",
            "any(test)",
            "any(test, all(test, unix))",
        ] {
            assert!(cfg_needs_test(yes, 8), "{yes}");
        }
        for no in [
            "",
            "unix",
            "not(test)",
            "all(not(test), unix)",
            "any(test, feature = \"testing\")",
            "any()",
            "all()",
            "feature = \"test\"",
            "all(test",
            "tests",
        ] {
            assert!(!cfg_needs_test(no, 8), "{no}");
        }
        // Nesting past the depth limit is taken not to need it.
        let deep = format!("{}test{}", "all(".repeat(9), ")".repeat(9));
        assert!(!cfg_needs_test(&deep, 8));
        let deep = format!("{}test{}", "all(".repeat(8), ")".repeat(8));
        assert!(cfg_needs_test(&deep, 8));
    }

    #[test]
    fn java_and_csharp_test_methods_are_marked() {
        let java = "class Client {
    void validate() {}

    @Test
    void validates() {}

    @org.junit.jupiter.params.ParameterizedTest
    @ValueSource(ints = {1})
    void validatesEach(int n) {}

    @Override
    public String toString() { return \"\"; }
}
";
        assert_eq!(
            test_chunks("src/main/java/Client.java", java),
            spans(&[
                (4, 5, "Client#validates()."),
                (7, 9, "Client#validatesEach()."),
            ])
        );
        let csharp = "public class Client
{
    public void Validate() {}

    [Fact]
    public void Validates() {}

    [Xunit.Theory, InlineData(1)]
    public void ValidatesEach(int n) {}

    [Obsolete]
    public void Old() {}
}

[TestFixtureAttribute]
public class Checks
{
    public void Helper() {}
}
";
        assert_eq!(
            test_chunks("src/Client.cs", csharp),
            spans(&[
                (5, 6, "Client#Validates()."),
                (8, 9, "Client#ValidatesEach()."),
                (15, 19, "Checks#"),
                (18, 18, "Checks#Helper()."),
            ])
        );
    }

    #[test]
    fn every_listed_test_marker_marks_its_definition() {
        // One case per name the chunker lists, and the forms each can be
        // written in, so taking a name off a list fails here.
        for attribute in [
            "test",
            "tokio::test",
            "tokio::test(flavor = \"multi_thread\")",
            "sqlx::test(migrations = \"./migrations\")",
            "rstest",
            "test_case(1 ; \"one\")",
            "test_case::test_case(1)",
            "quickcheck",
            "quickcheck_macros::quickcheck",
            "proptest",
            "test_strategy::proptest",
            "wasm_bindgen_test",
            "wasm_bindgen_test::wasm_bindgen_test",
            "cfg(test)",
        ] {
            let text = format!("fn lib() {{}}\n\n#[{attribute}]\nfn check() {{}}\n");
            assert_eq!(
                test_chunks("src/lib.rs", &text),
                spans(&[(3, 4, "check().")]),
                "{attribute}"
            );
        }
        for attribute in [
            "bench",
            "tests",
            "testing",
            "ignore",
            "cfg(feature = \"test\")",
        ] {
            let text = format!("fn lib() {{}}\n\n#[{attribute}]\nfn check() {{}}\n");
            assert_eq!(test_chunks("src/lib.rs", &text), spans(&[]), "{attribute}");
        }

        for annotation in [
            "@Test",
            "@org.junit.jupiter.api.Test",
            "@Test(expected = Exception.class)",
            "@ParameterizedTest",
            "@RepeatedTest(3)",
            "@TestFactory",
            "@TestTemplate",
        ] {
            let text = format!(
                "class Client {{\n    void lib() {{}}\n\n    {annotation}\n    void check() {{}}\n}}\n"
            );
            assert_eq!(
                test_chunks("src/main/java/Client.java", &text),
                spans(&[(4, 5, "Client#check().")]),
                "{annotation}"
            );
        }
        for annotation in ["@Override", "@Tests", "@BeforeEach", "@Deprecated"] {
            let text = format!(
                "class Client {{\n    void lib() {{}}\n\n    {annotation}\n    void check() {{}}\n}}\n"
            );
            assert_eq!(
                test_chunks("src/main/java/Client.java", &text),
                spans(&[]),
                "{annotation}"
            );
        }

        for attribute in [
            "Fact",
            "FactAttribute",
            "Xunit.Fact",
            "Theory",
            "Test",
            "TestCase(1)",
            "TestMethod",
            "DataTestMethod",
        ] {
            let text = format!(
                "public class Client\n{{\n    public void Lib() {{}}\n\n    [{attribute}]\n    public void Check() {{}}\n}}\n"
            );
            assert_eq!(
                test_chunks("src/Client.cs", &text),
                spans(&[(5, 6, "Client#Check().")]),
                "{attribute}"
            );
        }
        for attribute in ["TestClass", "TestFixture", "TestFixtureAttribute"] {
            let text = format!(
                "[{attribute}]\npublic class Checks\n{{\n    public void Helper() {{}}\n}}\n"
            );
            assert_eq!(
                test_chunks("src/Checks.cs", &text),
                spans(&[(1, 5, "Checks#"), (4, 4, "Checks#Helper().")]),
                "{attribute}"
            );
        }
        for attribute in ["Obsolete", "Tests", "SetUp", "Serializable"] {
            let text = format!(
                "[{attribute}]\npublic class Client\n{{\n    [{attribute}]\n    public void Check() {{}}\n}}\n"
            );
            assert_eq!(
                test_chunks("src/Client.cs", &text),
                spans(&[]),
                "{attribute}"
            );
        }
    }

    #[test]
    fn other_languages_mark_no_test() {
        // A Python `test_` function in a file that is no test file by its
        // path could be library code, so nothing says it is a test.
        let python = "def test_connection(host):\n    return ping(host)\n";
        assert_eq!(test_chunks("src/net.py", python), spans(&[]));
        let go = "package p\n\nfunc TestThing(t *testing.T) {}\n";
        assert_eq!(test_chunks("p/thing.go", go), spans(&[]));
    }

    #[test]
    fn python_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.py");
        assert_eq!(
            outline("app/sample.py", text),
            expect(&[
                ("window", 1, 4, ""),
                ("class", 7, 13, "Client#"),
                ("function", 8, 9, "Client#__init__()."),
                ("function", 11, 13, "Client#validate()."),
                ("function", 16, 20, "helper()."),
                ("function", 17, 18, "helper().inner()."),
            ])
        );
    }

    #[test]
    fn typescript_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.ts");
        let want = expect(&[
            ("window", 1, 1, ""),
            ("class", 3, 5, "Claims#"),
            ("class", 7, 10, "Grant#"),
            ("class", 12, 18, "Client#"),
            ("function", 13, 13, "Client#constructor()."),
            ("function", 15, 17, "Client#validate()."),
            ("function", 20, 22, "helper()."),
            ("function", 24, 26, "parse()."),
        ]);
        assert_eq!(outline("src/sample.ts", text), want);
        // The TSX grammar parses the same file the same way.
        assert_eq!(outline("src/sample.tsx", text), want);
    }

    #[test]
    fn javascript_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.js");
        assert_eq!(
            outline("lib/sample.js", text),
            expect(&[
                ("window", 1, 2, ""),
                ("class", 4, 8, "Client#"),
                ("function", 5, 7, "Client#validate()."),
                ("function", 10, 12, "helper()."),
                ("window", 14, 14, ""),
            ])
        );
    }

    #[test]
    fn go_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.go");
        assert_eq!(
            outline("sample/sample.go", text),
            expect(&[
                ("window", 1, 3, ""),
                ("class", 5, 8, "Client#"),
                ("class", 10, 12, "Verifier#"),
                ("function", 11, 11, "Verifier#Verify()."),
                ("function", 14, 16, "NewClient()."),
                ("function", 18, 20, "Client#Validate()."),
            ])
        );
    }

    #[test]
    fn c_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.c");
        let want = expect(&[
            ("window", 1, 2, ""),
            ("class", 4, 6, "CClient#"),
            ("class", 8, 8, "Mode#"),
            ("class", 9, 9, "Value#"),
            ("type_alias", 10, 10, "Count#"),
            ("function", 12, 14, "validate()."),
            ("function", 16, 18, "make_client()."),
            ("function", 20, 22, "make_names()."),
            // `typedef struct Pair { … } Pair;` names one definition: the
            // struct. The alias would repeat its name nested inside it.
            ("class", 24, 24, "Pair#"),
        ]);
        assert_eq!(outline("src/sample.c", text), want);
        assert_eq!(outline("include/sample.h", text), want);
    }

    #[test]
    fn c_forward_typedefs_keep_aliases_and_inline_tags() {
        let text = "typedef struct ForwardStruct ForwardStruct;\n\
                    typedef union ForwardUnion ForwardUnion;\n\
                    typedef enum ForwardEnum ForwardEnum;\n\
                    typedef struct Other StructAlias;\n\
                    typedef struct InlineStruct { int x; } InlineStruct;\n\
                    typedef union InlineUnion { int x; } InlineUnion;\n\
                    typedef enum InlineEnum { VALUE } InlineEnum;\n\
                    typedef struct Named { int x; } NamedAlias;\n\
                    typedef struct { int x; } Anonymous;\n";
        assert_eq!(
            outline("types.h", text),
            expect(&[
                ("type_alias", 1, 1, "ForwardStruct#"),
                ("type_alias", 2, 2, "ForwardUnion#"),
                ("type_alias", 3, 3, "ForwardEnum#"),
                ("type_alias", 4, 4, "StructAlias#"),
                ("class", 5, 5, "InlineStruct#"),
                ("class", 6, 6, "InlineUnion#"),
                ("class", 7, 7, "InlineEnum#"),
                ("type_alias", 8, 8, "NamedAlias#"),
                ("class", 8, 8, "NamedAlias#Named#"),
                ("type_alias", 9, 9, "Anonymous#"),
            ])
        );
    }

    #[test]
    fn c_forward_typedefs_with_no_or_unrelated_complete_tags_remain_symbols() {
        let text = "typedef struct A A;\n\
                    typedef union B B;\n\
                    typedef enum C C;\n";
        let want = expect(&[
            ("type_alias", 1, 1, "A#"),
            ("type_alias", 2, 2, "B#"),
            ("type_alias", 3, 3, "C#"),
        ]);
        assert_eq!(outline("forward.h", text), want);

        // An unrelated tag and a matching tag inside prototype scope cannot
        // replace any alias. Adding a matching in-scope tag replaces only A.
        let unrelated =
            format!("{text}struct Other {{ int x; }};\nvoid f(union B {{ int x; }} b);\n");
        assert_eq!(
            outline("forward.h", &unrelated),
            [
                want.clone(),
                expect(&[("class", 4, 4, "Other#"), ("class", 5, 5, "")]),
            ]
            .concat()
        );
        let mixed = format!("{unrelated}struct A {{ int x; }};\n");
        assert_eq!(
            outline("forward.h", &mixed),
            expect(&[
                ("window", 1, 1, ""),
                ("type_alias", 2, 2, "B#"),
                ("type_alias", 3, 3, "C#"),
                ("class", 4, 4, "Other#"),
                ("class", 5, 5, ""),
                ("class", 6, 6, "A#"),
            ])
        );
    }

    #[test]
    fn c_forward_typedef_prefers_same_scope_tag_in_either_order() {
        for (tag, body) in [("struct", "int x;"), ("union", "int x;"), ("enum", "VALUE")] {
            let alias = format!("typedef {tag} Node Node;");
            let definition = format!("{tag} Node {{ {body} }};");
            assert_eq!(
                outline("types.h", &format!("{alias}\n{definition}\n")),
                expect(&[("window", 1, 1, ""), ("class", 2, 2, "Node#")]),
                "{tag} alias first"
            );
            assert_eq!(
                outline("types.h", &format!("{definition}\n{alias}\n")),
                expect(&[("class", 1, 1, "Node#"), ("window", 2, 2, "")]),
                "{tag} tag first"
            );
        }
    }

    #[test]
    fn c_forward_typedef_matches_each_same_named_tag_in_its_own_scope() {
        let text = "void first(void) {\n\
                    typedef struct Node Node;\n\
                    struct Node { int x; };\n}\n\
                    void second(void) {\n\
                    typedef struct Node Node;\n\
                    struct Node { int y; };\n}\n\
                    void third(void) {\n\
                    typedef struct Node Node;\n}\n";
        assert_eq!(
            outline("scopes.c", text),
            expect(&[
                ("function", 1, 4, "first()."),
                ("class", 3, 3, "first().Node#"),
                ("function", 5, 8, "second()."),
                ("class", 7, 7, "second().Node#"),
                ("function", 9, 11, "third()."),
                ("type_alias", 10, 10, "third().Node#"),
            ])
        );
    }

    #[test]
    fn c_forward_typedef_matches_inside_include_guards_and_the_same_branch() {
        let text = "#ifndef SAMPLE_H\n#define SAMPLE_H\n\
                    typedef struct Guarded Guarded;\nstruct Guarded { int x; };\n\
                    #if USE_FIRST\n#else\n\
                    typedef union Branch Branch;\nunion Branch { int x; };\n\
                    #endif\n#endif\n\
                    void f(void) {\n\
                    typedef struct Block Block;\nstruct Block { int x; };\n}\n";
        let chunks = Chunker::new().unwrap().chunk("guarded.h", text);
        let symbols: Vec<_> = chunks
            .iter()
            .filter_map(|c| {
                c.symbol
                    .as_ref()
                    .map(|s| (c.start_line, s.descriptor.as_str()))
            })
            .collect();
        assert_eq!(
            symbols,
            [
                (4, "Guarded#"),
                (8, "Branch#"),
                (11, "f()."),
                (13, "f().Block#")
            ]
        );
    }

    #[test]
    fn c_forward_typedef_does_not_match_different_tags_or_scopes() {
        for (text, expect_tag) in [
            ("typedef struct Node Node;\nunion Node { int x; };\n", ""),
            (
                "typedef struct Node Node;\ntypedef struct Node { int x; } Other;\n",
                "Other#Node#",
            ),
            (
                "typedef struct Node Node;\nvoid f(void) { struct Node { int x; }; }\n",
                "f().Node#",
            ),
            (
                "typedef struct Node Node;\nvoid prototype(struct Node { int x; } arg);\n",
                "",
            ),
        ] {
            let chunks = outline("types.h", text);
            assert!(
                chunks.contains(&("type_alias", 1, 1, "Node#".into())),
                "{text}: {chunks:?}"
            );
            assert!(
                chunks.contains(&("class", 2, 2, expect_tag.into())),
                "{text}: {chunks:?}"
            );
        }
        for inner in [
            "{ struct Node { int x; }; }",
            "for (struct Node { int x; } value;;) {}",
        ] {
            let text = format!("void g(void) {{\ntypedef struct Node Node;\n{inner}\n}}\n");
            assert_eq!(
                outline("types.c", &text),
                expect(&[
                    ("function", 1, 4, "g()."),
                    ("type_alias", 2, 2, "g().Node#"),
                    ("class", 3, 3, ""),
                ]),
                "{inner}"
            );
        }
    }

    #[test]
    fn c_forward_typedef_does_not_match_across_conditional_branches() {
        let alias = "typedef struct Node Node;";
        let tag = "struct Node { int x; };";
        for text in [
            format!("#if A\n{alias}\n#else\n{tag}\n#endif\n"),
            format!("#if A\n{alias}\n#elif B\n{tag}\n#endif\n"),
            format!("#if A\n{alias}\n#endif\n#if B\n{tag}\n#endif\n"),
            format!("{alias}\n#if A\n{tag}\n#endif\n"),
        ] {
            let chunks = Chunker::new().unwrap().chunk("types.h", &text);
            assert!(
                chunks.iter().any(|c| c.kind == ChunkKind::TypeAlias
                    && c.text == alias
                    && c.symbol.as_ref().is_some_and(|s| s.descriptor == "Node#")),
                "{text}: {chunks:?}"
            );
            assert!(
                chunks
                    .iter()
                    .any(|c| c.kind == ChunkKind::Class && c.symbol.is_none()),
                "{text}: {chunks:?}"
            );
        }
    }

    #[test]
    fn c_forward_typedef_scope_walk_is_bounded() {
        // From the tag: its declaration, N `preproc_if` nodes, then the
        // translation unit. At 31 wrappers that's 33 ancestors (past 32).
        for (depth, matched) in [(30, true), (31, false), (2048, false)] {
            for tag_first in [false, true] {
                let alias = "typedef struct Deep Deep;";
                let tag = "struct Deep { int x; } value;";
                let (first, second) = if tag_first {
                    (tag, alias)
                } else {
                    (alias, tag)
                };
                let text = format!(
                    "{}{first}\n{second}\n{}",
                    "#if A\n".repeat(depth),
                    "#endif\n".repeat(depth)
                );
                let chunks = Chunker::new().unwrap().chunk("deep.h", &text);
                let alias_chunk = chunks.iter().find(|c| c.kind == ChunkKind::TypeAlias);
                let tag_chunk = chunks.iter().find(|c| c.kind == ChunkKind::Class).unwrap();
                assert_eq!(
                    alias_chunk.is_none(),
                    matched,
                    "depth {depth}, tag first {tag_first}"
                );
                assert_eq!(
                    tag_chunk.symbol.is_some(),
                    matched || tag_first,
                    "depth {depth}, tag first {tag_first}"
                );
                if let Some(c) = alias_chunk {
                    assert_eq!(
                        c.symbol.is_some(),
                        !tag_first,
                        "depth {depth}, tag first {tag_first}"
                    );
                }
            }
        }
    }

    #[test]
    fn csharp_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.cs");
        assert_eq!(
            outline("src/Sample.cs", text),
            expect(&[
                ("window", 1, 3, ""),
                ("class", 5, 8, "IVerifier#"),
                ("function", 7, 7, "IVerifier#Verify()."),
                ("class", 10, 14, "Grant#"),
                ("class", 16, 29, "Client#"),
                ("function", 18, 21, "Client#Client()."),
                ("function", 25, 28, "Client#Validate()."),
            ])
        );
    }

    #[test]
    fn java_fixture() {
        let text = include_str!("../tests/fixtures/chunk/sample.java");
        assert_eq!(
            outline("src/sample.java", text),
            expect(&[
                ("window", 1, 1, ""),
                ("class", 3, 33, "Client#"),
                ("function", 6, 7, "Client#Client()."),
                ("function", 9, 9, "Client#Client(+1)."),
                ("function", 11, 15, "Client#validate()."),
                ("function", 17, 17, "Client#validate(+1)."),
                ("function", 20, 20, "Client#plain()."),
                ("function", 21, 21, "Client#next()."),
                ("class", 23, 27, "Client#Verifier#"),
                ("function", 25, 26, "Client#Verifier#verify()."),
                ("class", 29, 32, "Client#Inner#"),
                ("function", 30, 30, "Client#Inner#Inner()."),
                ("function", 31, 31, "Client#Inner#run()."),
                ("window", 35, 35, ""),
                ("class", 37, 39, "Detached#"),
                ("function", 38, 38, "Detached#execute()."),
                ("class", 41, 49, "Status#"),
                ("function", 45, 48, "Status#active()."),
                ("class", 51, 53, "Point#"),
                ("function", 52, 52, "Point#sum()."),
                ("class", 55, 57, "Note#"),
            ])
        );
    }

    #[test]
    fn java_uncovered_lines_use_bounded_windows() {
        let text = format!(
            "{}\nclass Client {{}}\n{}",
            "import a.b.C;\n".repeat(61),
            "// tail\n".repeat(61)
        );
        assert_eq!(
            outline("sample.java", &text),
            expect(&[
                ("window", 1, 60, ""),
                ("window", 61, 61, ""),
                ("class", 63, 63, "Client#"),
                ("window", 64, 123, ""),
                ("window", 124, 124, ""),
            ])
        );
    }

    #[test]
    fn top_level_variables_and_type_aliases_are_definitions() {
        let python = "CurrentUser = Annotated[ClaimsPrincipal, Depends(get_user)]\n\
                      TIMEOUT: int = 30\n\
                      type Claims = dict[str, str]\n\
                      a, b = 1, 2\n\
                      def f():\n    local = 1\n";
        assert_eq!(
            outline("app/deps.py", python),
            expect(&[
                ("variable", 1, 1, "CurrentUser."),
                ("variable", 2, 2, "TIMEOUT."),
                ("type_alias", 3, 3, "Claims#"),
                ("window", 4, 4, ""),
                ("function", 5, 6, "f()."),
            ])
        );
        let ts = "export type Claims = Record<string, string>;\n\
                  export const TIMEOUT = 30;\n\
                  const parse = (raw: string) => raw;\n\
                  let a = 1, b = 2;\n\
                  function f() { const local = 1; }\n";
        let want = expect(&[
            ("type_alias", 1, 1, "Claims#"),
            ("variable", 2, 2, "TIMEOUT."),
            ("function", 3, 3, "parse()."),
            ("variable", 4, 4, "a."),
            ("variable", 4, 4, "b."),
            ("function", 5, 5, "f()."),
        ]);
        assert_eq!(outline("src/deps.ts", ts), want);
        let js = "export const TIMEOUT = 30;\nvar Client = class {};\nconst f = function () {};\n";
        assert_eq!(
            outline("lib/deps.js", js),
            expect(&[
                ("variable", 1, 1, "TIMEOUT."),
                ("variable", 2, 2, "Client."),
                ("function", 3, 3, "f()."),
            ])
        );
        let rust = "pub const TIMEOUT: u32 = 30;\nstatic NAME: &str = \"x\";\npub type Claims = Vec<String>;\nimpl Client { const MAX: u8 = 1; }\n";
        assert_eq!(
            outline("src/deps.rs", rust),
            expect(&[
                ("variable", 1, 1, "TIMEOUT."),
                ("variable", 2, 2, "NAME."),
                ("type_alias", 3, 3, "Claims#"),
                ("class", 4, 4, ""),
                ("variable", 4, 4, "Client#MAX."),
            ])
        );
        let go = "package deps\n\
                  const Timeout = 30\n\
                  var (\n\tA = 1\n\tB = 2\n)\n\
                  type Mode int\n\
                  type Handler = func()\n\
                  type Client struct{}\n\
                  func f() { const local = 1 }\n";
        assert_eq!(
            outline("deps/deps.go", go),
            expect(&[
                ("window", 1, 1, ""),
                ("variable", 2, 2, "Timeout."),
                ("window", 3, 3, ""),
                ("variable", 4, 4, "A."),
                ("variable", 5, 5, "B."),
                ("type_alias", 7, 7, "Mode#"),
                ("type_alias", 8, 8, "Handler#"),
                ("class", 9, 9, "Client#"),
                ("function", 10, 10, "f()."),
            ])
        );
        // A grouped `const` holds its specs directly; only `var` has a list.
        let grouped = "package deps\nconst (\n\tX = 1\n\tY = 2\n)\n";
        assert_eq!(
            outline("deps/consts.go", grouped),
            expect(&[
                ("window", 1, 2, ""),
                ("variable", 3, 3, "X."),
                ("variable", 4, 4, "Y."),
            ])
        );
    }

    #[test]
    fn doc_comments_and_attributes_join_their_definition() {
        // Doc comments and attributes directly above, in any order; a blank
        // line, a plain comment or a module's `//!` doc stops the run.
        let rust = "//! Module docs.\n\
                    fn first() {}\n\
                    \n\
                    /// Fetches the metadata.\n\
                    #[inline]\n\
                    /** More. */\n\
                    pub fn fetch() {}\n\
                    \n\
                    /// Detached.\n\
                    \n\
                    // Not documentation.\n\
                    struct Plain;\n\
                    impl Plain {\n    /// Validates.\n    fn validate() {}\n}\n";
        assert_eq!(
            outline("doc.rs", rust),
            expect(&[
                ("window", 1, 1, ""),
                ("function", 2, 2, "first()."),
                ("function", 4, 7, "fetch()."),
                ("window", 9, 11, ""),
                ("class", 12, 12, "Plain#"),
                ("class", 13, 16, ""),
                ("function", 14, 15, "Plain#validate()."),
            ])
        );
        // Every comment directly above, through `export`, `type`, `const`
        // and `var` keywords; never a comment that ends a line of code.
        let go = "package p\n\
                  \n\
                  // FetchConfiguration fetches the discovery metadata.\n\
                  //\n\
                  // It caches nothing.\n\
                  func FetchConfiguration() {}\n\
                  \n\
                  // Client is a client.\n\
                  type Client struct{}\n\
                  \n\
                  /* Timeout is in seconds. */\n\
                  const Timeout = 30\n\
                  \n\
                  var (\n\
                  \t// A is first.\n\
                  \tA = 1 // one\n\
                  \tB = 2\n\
                  )\n\
                  \n\
                  // Validate checks a token.\n\
                  func (c *Client) Validate() {}\n";
        assert_eq!(
            outline("p/p.go", go),
            expect(&[
                ("window", 1, 1, ""),
                ("function", 3, 6, "FetchConfiguration()."),
                ("class", 8, 9, "Client#"),
                ("variable", 11, 12, "Timeout."),
                ("window", 14, 14, ""),
                ("variable", 15, 16, "A."),
                ("variable", 17, 17, "B."),
                ("function", 20, 21, "Client#Validate()."),
            ])
        );
        // JSDoc blocks and decorators, exported or not; a plain comment
        // stays out.
        let ts = "/** Fetches the metadata. */\n\
                  export function fetch() {}\n\
                  \n\
                  // Not documentation.\n\
                  function plain() {}\n\
                  \n\
                  /**\n * The client.\n */\n\
                  @Injectable()\n\
                  export class Client {\n\
                  \x20 /** Validates. */\n\
                  \x20 @Log()\n\
                  \x20 validate() {}\n\
                  }\n\
                  \n\
                  /** Parses. */\n\
                  export const parse = (raw: string) => raw;\n";
        let want = expect(&[
            ("function", 1, 2, "fetch()."),
            ("window", 4, 4, ""),
            ("function", 5, 5, "plain()."),
            ("class", 7, 15, "Client#"),
            ("function", 12, 14, "Client#validate()."),
            ("function", 17, 18, "parse()."),
        ]);
        assert_eq!(outline("src/doc.ts", ts), want);
        assert_eq!(outline("src/doc.tsx", ts), want);
        let js = "/** Fetches. */\n\
                  function fetch() {}\n\
                  \n\
                  class Client {\n\
                  \x20 /** Validates. */\n\
                  \x20 validate() {}\n\
                  }\n";
        assert_eq!(
            outline("lib/doc.js", js),
            expect(&[
                ("function", 1, 2, "fetch()."),
                ("class", 4, 7, "Client#"),
                ("function", 5, 6, "Client#validate()."),
            ])
        );
        // XML doc comments (`///`) and `/** */`; a plain comment stays out.
        let cs = "/// <summary>The client.</summary>\n\
                  public class Client\n\
                  {\n\
                  \x20   /** Validates. */\n\
                  \x20   [Obsolete]\n\
                  \x20   public bool Validate() { return true; }\n\
                  \n\
                  \x20   // Not documentation.\n\
                  \x20   public void Plain() {}\n\
                  }\n";
        assert_eq!(
            outline("src/Doc.cs", cs),
            expect(&[
                ("class", 1, 10, "Client#"),
                ("function", 4, 6, "Client#Validate()."),
                ("function", 9, 9, "Client#Plain()."),
            ])
        );
        // The parser reads a run of `///` lines as one node. A blank line
        // still parts it from what is below, `////` is a plain comment, and
        // a run that starts at the end of a line of code still documents
        // the definition below it.
        let runs = "public class Runs\n\
                    {\n\
                    \x20   /// <summary>One.</summary>\n\
                    \x20   /// <returns>Nothing.</returns>\n\
                    \x20   public void Joined() {}\n\
                    \n\
                    \x20   /// Detached.\n\
                    \n\
                    \x20   public void Apart() {}\n\
                    \n\
                    \x20   //// Not documentation.\n\
                    \x20   public void Slashes() {}\n\
                    \n\
                    \x20   public int X; /// Trails X.\n\
                    \x20   public void Below() {}\n\
                    \n\
                    \x20   public int Y; /// Trails Y.\n\
                    \x20   /// Documents Last.\n\
                    \x20   public void Last() {}\n\
                    }\n";
        assert_eq!(
            outline("src/Runs.cs", runs),
            expect(&[
                ("class", 1, 20, "Runs#"),
                ("function", 3, 5, "Runs#Joined()."),
                ("function", 9, 9, "Runs#Apart()."),
                ("function", 12, 12, "Runs#Slashes()."),
                ("function", 15, 15, "Runs#Below()."),
                ("function", 18, 19, "Runs#Last()."),
            ])
        );
        let gap = "public class Gap\n\
                   {\n\
                   \x20   /// Detached.\n\
                   \n\
                   \x20   /// Attached.\n\
                   \x20   public void Method() {}\n\
                   }\n";
        assert_eq!(
            outline("src/Gap.cs", gap),
            expect(&[("class", 1, 7, "Gap#"), ("function", 5, 6, "Gap#Method()."),])
        );
    }

    #[test]
    fn csharp_reads_only_the_first_branch_of_an_if() {
        // A limit of the grammar that docs/how-it-works.md states: change the
        // page when this changes.
        let text = "public class Both\n\
                    {\n\
                    #if NETFRAMEWORK\n\
                    \x20   public void Framework() {}\n\
                    #else\n\
                    \x20   public void Modern() {}\n\
                    #endif\n\
                    \x20   public int Split() =>\n\
                    #if NETFRAMEWORK\n\
                    \x20       1;\n\
                    #else\n\
                    \x20       2;\n\
                    #endif\n\
                    }\n";
        assert_eq!(
            outline("src/Both.cs", text),
            expect(&[
                ("class", 1, 14, "Both#"),
                ("function", 4, 4, "Both#Framework()."),
                ("function", 8, 10, "Both#Split()."),
            ])
        );
    }

    #[test]
    fn symbols_carry_name_and_kind() {
        let text = include_str!("../tests/fixtures/chunk/sample.go");
        let mut chunker = Chunker::new().unwrap();
        let symbols: Vec<_> = chunker
            .chunk("sample.go", text)
            .into_iter()
            .filter_map(|c| c.symbol)
            .map(|s| (s.name, s.kind))
            .collect();
        assert_eq!(
            symbols,
            [
                ("Client".to_string(), SymbolKind::Struct),
                ("Verifier".to_string(), SymbolKind::Interface),
                ("Verify".to_string(), SymbolKind::Method),
                ("NewClient".to_string(), SymbolKind::Function),
                ("Validate".to_string(), SymbolKind::Method),
            ]
        );
    }

    #[test]
    fn chunk_text_borrows_whole_lines() {
        let text = include_str!("../tests/fixtures/chunk/sample.py");
        let mut chunker = Chunker::new().unwrap();
        let chunks = chunker.chunk("sample.py", text);
        let validate = chunks.iter().find(|c| c.start_line == 11).unwrap();
        assert_eq!(
            validate.text,
            "    @staticmethod\n    def validate(token):\n        return bool(token)"
        );
    }

    #[test]
    fn duplicate_names_keep_ids_unique() {
        let text = "struct Dup;\n#[cfg(test)]\nstruct Dup;\nmod m { fn new() {} }\nfn new() {}\nimpl<T> Wrap<T> { fn new() {} }\nimpl a::Path { fn new() {} }\n";
        assert_eq!(
            outline("dup.rs", text),
            expect(&[
                ("class", 1, 1, "Dup#"),
                ("class", 2, 3, ""),
                ("function", 4, 4, "new()."),
                ("function", 5, 5, "new(+1)."),
                ("class", 6, 6, ""),
                ("function", 6, 6, "Wrap#new()."),
                ("class", 7, 7, ""),
                ("function", 7, 7, "Path#new()."),
            ])
        );
    }

    #[test]
    fn deep_nesting_stops_at_the_depth_limit_and_the_cap() {
        // 20,000 nested functions, 180 KB: quadratic memory would need
        // gigabytes. Each nested chunk repeats most of the file, so the
        // chunk-byte cap stops them well before the depth limit does.
        let depth = 20_000;
        let text = "fn f() {\n".repeat(depth) + &"}\n".repeat(depth);
        let mut chunker = Chunker::new().unwrap();
        let got = chunker.chunk_file("deep.rs", &text);
        assert!(got.flattened);
        assert!(got.chunks.len() <= code::MAX_DEPTH);
        let bytes: usize = got.chunks.iter().map(|c| c.text.len()).sum();
        assert!(bytes <= CHUNK_BYTES_FACTOR * text.len(), "{bytes}");
        let deepest = got.chunks.last().unwrap().symbol.as_ref().unwrap();
        assert_eq!(deepest.descriptor, "f().".repeat(got.chunks.len()));
    }

    #[test]
    fn nested_chunks_stop_at_four_times_the_file_size() {
        // A minified bundle: one line holding 200 nested functions. Every
        // nested chunk's text is that whole line, so keeping them all would
        // store the file 200 times over.
        let text = "function f(){".repeat(200) + &"}".repeat(200) + "\n";
        let mut chunker = Chunker::new().unwrap();
        let got = chunker.chunk_file("bundle.js", &text);
        assert!(got.flattened);
        let bytes: usize = got.chunks.iter().map(|c| c.text.len()).sum();
        assert!(
            bytes <= CHUNK_BYTES_FACTOR * text.len(),
            "{bytes} > 4 x {}",
            text.len()
        );
        // The top-level definition is always kept.
        assert_eq!(got.chunks[0].symbol.as_ref().unwrap().descriptor, "f().");
        // An ordinary file stays under the cap and keeps its outline.
        let text = "function a() {\n  function b() {}\n}\n";
        let got = chunker.chunk_file("small.js", text);
        assert!(!got.flattened);
        assert_eq!(got.chunks, chunker.chunk("small.js", text));
        assert_eq!(got.chunks.len(), 2);
    }

    #[test]
    fn long_names_get_no_symbol_and_their_members_none_either() {
        // A long impl target with many methods: copying its name into every
        // method's descriptor would take memory quadratic in the file.
        let name = "N".repeat(code::MAX_DESCRIPTOR);
        let text = format!(
            "impl {name} {{\n{}}}\nfn after() {{}}\n",
            "fn a() {}\n".repeat(1_000)
        );
        let mut chunker = Chunker::new().unwrap();
        let chunks = chunker.chunk("long.rs", &text);
        assert_eq!(chunks.len(), 1_002);
        let symbols: Vec<_> = chunks.iter().filter_map(|c| c.symbol.as_ref()).collect();
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].descriptor, "after().");
        // A type whose own descriptor fits keeps it.
        let fits = "N".repeat(code::MAX_DESCRIPTOR - 1);
        let got = outline("fits.rs", &format!("struct {fits};\n"));
        assert_eq!(got, expect(&[("class", 1, 1, &format!("{fits}#"))]));
    }

    #[test]
    fn descriptors_stop_when_the_file_budget_is_spent() {
        // Each method's descriptor is about 500 bytes; the budget runs out
        // part way through, and later definitions get no symbol.
        let name = "N".repeat(490);
        let methods: String = (0..40_000).map(|i| format!("fn a{i}() {{}}\n")).collect();
        let text = format!("impl {name} {{\n{methods}}}\n");
        let mut chunker = Chunker::new().unwrap();
        let chunks = chunker.chunk("wide.rs", &text);
        assert_eq!(chunks.len(), 40_001);
        let bytes: usize = chunks
            .iter()
            .filter_map(|c| c.symbol.as_ref())
            .map(|s| s.descriptor.len())
            .sum();
        assert!(bytes <= code::DESCRIPTOR_BUDGET, "{bytes}");
        assert!(
            bytes > code::DESCRIPTOR_BUDGET - 2 * code::MAX_DESCRIPTOR,
            "{bytes}"
        );
        assert!(chunks.last().unwrap().symbol.is_none());
    }

    #[test]
    fn impl_targets_behind_references_and_dyn_name_their_type() {
        let text = "impl<'a> IntoIterator for &'a Foo { fn into_iter() {} }\nimpl dyn Any { fn is() {} }\nimpl Bar for *const Baz { fn get() {} }\n";
        assert_eq!(
            outline("refs.rs", text),
            expect(&[
                ("class", 1, 1, ""),
                ("function", 1, 1, "Foo#into_iter()."),
                ("class", 2, 2, ""),
                ("function", 2, 2, "Any#is()."),
                ("class", 3, 3, ""),
                ("function", 3, 3, "Baz#get()."),
            ])
        );
    }

    #[test]
    fn interface_methods_without_bodies() {
        assert_eq!(
            outline("i.ts", "interface I {\n  run(): void;\n}\n"),
            expect(&[("class", 1, 3, "I#"), ("function", 2, 2, "I#run().")])
        );
        assert_eq!(
            outline("i.go", "package p\n\ntype I interface {\n\tRun() bool\n}\n"),
            expect(&[
                ("window", 1, 1, ""),
                ("class", 3, 5, "I#"),
                ("function", 4, 4, "I#Run()."),
            ])
        );
    }

    #[test]
    fn named_class_expressions() {
        let text = "const C = class Client {\n  validate() {}\n};\n";
        let want = expect(&[
            ("class", 1, 3, "Client#"),
            ("function", 2, 2, "Client#validate()."),
        ]);
        assert_eq!(outline("c.js", text), want);
        assert_eq!(outline("c.ts", text), want);
    }

    #[test]
    fn typescript_class_arrow_properties_are_methods() {
        // A class property holding a function is a method, like a method
        // definition; a property holding a value is not a definition.
        let text = "class API {\n  static updateScene = (a: number) => {\n  };\n  private helper = function () {};\n  count = 0;\n}\n";
        let want = expect(&[
            ("class", 1, 6, "API#"),
            ("function", 2, 3, "API#updateScene()."),
            ("function", 4, 4, "API#helper()."),
        ]);
        assert_eq!(outline("src/api.ts", text), want);
        assert_eq!(outline("src/api.tsx", text), want);
        assert_eq!(
            outline("lib/c.js", "class C {\n  handle = () => {};\n}\n"),
            expect(&[("class", 1, 3, "C#"), ("function", 2, 2, "C#handle().")])
        );
    }

    #[test]
    fn javascript_prototype_methods_are_methods() {
        // `X.prototype.m = function` defines a method of `X`; a function
        // assigned to `X.other` is not on the prototype.
        let text = "function Defaults() {}\nDefaults.prototype.set = function (k, v) {\n};\nDefaults.prototype.apply = (o) => o;\nDefaults.other = function () {};\n";
        let want = expect(&[
            ("function", 1, 1, "Defaults()."),
            ("function", 2, 3, "Defaults#set()."),
            ("function", 4, 4, "Defaults#apply()."),
            ("window", 5, 5, ""),
        ]);
        assert_eq!(outline("lib/defaults.js", text), want);
        assert_eq!(outline("src/defaults.ts", text), want);
    }

    #[test]
    fn c_function_like_macros_and_file_scope_tables() {
        // A function-like macro and a file-scope declaration with a brace
        // initialiser (inside a preprocessor conditional too) are
        // definitions; an object-like macro, a scalar, an `extern` and a
        // table inside a function, conditional or not, are not.
        let text = "#define REG 0x1c8\n\
                    #define OFFSET(p, q) ((p) + (q))\n\
                    static const struct id ids[] = {\n\
                    \x20 { 1 },\n\
                    };\n\
                    static struct clk src = {\n\
                    \x20 .rate = 1,\n\
                    };\n\
                    static const char *const names[] = { \"a\" };\n\
                    static int count = 0;\n\
                    extern int table[];\n\
                    #ifdef CONFIG_X\n\
                    static int guarded[] = { 1 };\n\
                    #endif\n\
                    void f(void) {\n\
                    \x20 static int local[] = { 1 };\n\
                    #ifdef CONFIG_Y\n\
                    \x20 static int inner[] = { 1 };\n\
                    #endif\n\
                    }\n";
        assert_eq!(
            outline("drivers/clk.c", text),
            expect(&[
                ("window", 1, 1, ""),
                ("function", 2, 2, "OFFSET()."),
                ("variable", 3, 5, "ids."),
                ("variable", 6, 8, "src."),
                ("variable", 9, 9, "names."),
                ("window", 10, 12, ""),
                ("variable", 13, 13, "guarded."),
                ("window", 14, 14, ""),
                ("function", 15, 20, "f()."),
            ])
        );
    }

    #[test]
    fn object_literal_methods_need_a_named_object() {
        // A method is a definition in an object that a variable, an
        // assignment or `export default` names; in an argument, an array or
        // a nested object it stays in the chunk around it.
        let lines = [
            "export const api = {",
            "  get(id) {},",
            "};",
            "module.exports = { run() {} };",
            "export default { mount() {} };",
            "const c = { m() {} } as const;",
            "register({",
            "  perform() {},",
            "});",
            "Object.defineProperty(M, \"x\", { get() {} });",
            "const list = [{ onClick() {} }];",
            "const nested = { inner: { deep() {} } };",
        ];
        let want = expect(&[
            ("variable", 1, 3, "api."),
            ("function", 2, 2, "api.get()."),
            ("function", 4, 4, "run()."),
            ("function", 5, 5, "mount()."),
            ("variable", 6, 6, "c."),
            ("function", 6, 6, "c.m()."),
            ("window", 7, 10, ""),
            ("variable", 11, 11, "list."),
            ("variable", 12, 12, "nested."),
        ]);
        let ts = lines.join("\n") + "\n";
        assert_eq!(outline("src/api.ts", &ts), want);
        let js = ts.replace(" as const", "");
        assert_eq!(outline("lib/api.js", &js), want);
    }

    #[test]
    fn markdown_inline_code_is_not_a_fence() {
        let text = "```inline```\n# Real\ntext\n";
        assert_eq!(
            outline("a.md", text),
            expect(&[("window", 1, 1, ""), ("section", 2, 3, "Real")])
        );
    }

    #[test]
    fn broken_or_empty_code_still_chunks() {
        assert!(outline("empty.rs", "").is_empty());
        // tree-sitter recovers from syntax errors; the text stays searchable.
        let got = outline("broken.rs", "fn ok() {}\nfn broken( {\nlet x = ;\n");
        assert_eq!(got[0], ("function", 1, 1, "ok().".to_string()));
        assert!(got.iter().any(|c| c.2 == 3), "{got:?}");
    }

    #[test]
    fn crlf_line_endings() {
        let got = outline("crlf.rs", "fn a() {}\r\n\r\nfn b() {\r\n}");
        assert_eq!(
            got,
            expect(&[("function", 1, 1, "a()."), ("function", 3, 4, "b().")])
        );
    }

    #[test]
    fn scip_id_prefixes_source_and_path() {
        let symbol = Symbol {
            name: "validate".into(),
            kind: SymbolKind::Method,
            descriptor: "Client#validate().".into(),
        };
        assert_eq!(
            symbol.scip_id("identity-model", "src/client.rs"),
            "codecite . identity-model . src/`client.rs`/Client#validate()."
        );
        assert_eq!(
            symbol.scip_id("my repo", "a`b/c"),
            "codecite . my  repo . `a``b`/c/Client#validate()."
        );
    }

    #[test]
    fn escape_name_follows_scip() {
        assert_eq!(code::escape_name("new"), "new");
        assert_eq!(code::escape_name("$el-x+1"), "$el-x+1");
        assert_eq!(code::escape_name("größe"), "`größe`");
        assert_eq!(
            code::escape_name("[Symbol.iterator]"),
            "`[Symbol.iterator]`"
        );
        assert_eq!(code::escape_name(""), "``");
    }
}
