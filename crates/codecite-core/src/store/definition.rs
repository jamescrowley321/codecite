//! Finding where a symbol is defined: the tree-sitter symbols an index run
//! stores, looked up by name, each cited.

use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;

use super::read::copy_instruction;
use super::search::{MAX_SEARCH_LIMIT, code_citation, name_key, snippet};
use super::{Store, stored_role};
use crate::{Error, Result, Role};

/// How sure a tree-sitter definition is: extracted (2) on the confidence
/// ladder, below an exact SCIP one (3).
const TREESITTER_CONFIDENCE: u8 = 2;

/// The providers that found a definition and how sure they are, from its
/// symbol's `provider` and `local_id`: a SCIP ID that replaced a tree-sitter
/// one was found by both.
pub(super) fn provenance(provider: &str, local_id: Option<&str>) -> (Vec<&'static str>, u8) {
    match (provider, local_id) {
        ("scip", Some(_)) => (vec!["scip", "treesitter"], super::scip::SCIP_CONFIDENCE),
        ("scip", None) => (vec!["scip"], super::scip::SCIP_CONFIDENCE),
        _ => (vec!["treesitter"], TREESITTER_CONFIDENCE),
    }
}

/// The most names a [`Error::NoSuchSymbol`] suggests.
const MAX_CANDIDATES: usize = 5;

/// Every definition of a symbol, best first: what `codecite def --json`
/// prints and the MCP `definition` tool returns, as the same JSON.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Definitions {
    /// The symbol as asked for.
    pub symbol: String,
    /// Whether more than one definition matched, so the caller must pick
    /// one rather than take the first.
    pub ambiguous: bool,
    /// How many definitions matched, which may be more than `results`
    /// holds.
    pub total: usize,
    /// The definitions, at most 50 (`MAX_SEARCH_LIMIT`): source first, then
    /// docs, examples and tests, each by source, path and line.
    pub results: Vec<Definition>,
}

/// One definition site, in the shape the CLI prints as JSON and the MCP
/// server returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Definition {
    /// The definition's lines: `repo@sha:path#L10-L42`. `read` it for the
    /// whole text.
    pub citation: String,
    /// The name as written in the code.
    pub symbol: String,
    /// The definition's symbol ID: its SCIP symbol string when a SCIP
    /// index gave it one, else codecite's own SCIP-shaped local ID. The
    /// graph tools take it as `symbol`.
    pub id: String,
    /// What it defines: `function`, `method`, `class`, `struct`, `enum`,
    /// `trait`, `interface`, `variable` or `type_alias`.
    pub kind: String,
    /// What the definition's file is for: `source`, `test`, `example` or
    /// `docs`.
    pub role: &'static str,
    /// How agents may use the source: `adapt`, `approach_only` or `quote`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_class: Option<String>,
    /// When the definition's source was last indexed.
    pub indexed_at: String,
    /// Whether the file differed from the cited commit when it was indexed.
    pub dirty: bool,
    /// The definition's first 40 lines (`MAX_SNIPPET_LINES`), cut to 4 KiB
    /// (`MAX_SNIPPET_BYTES`).
    pub snippet: String,
    /// Whether the snippet stops before the end of the definition. The
    /// citation still names all of it.
    pub snippet_truncated: bool,
    /// The providers that found the definition: `treesitter`, and `scip`
    /// when a SCIP index gave it its ID.
    pub providers: Vec<&'static str>,
    /// How sure they are: 3 exact, 2 extracted, 1 inferred, 0 ambiguous.
    pub confidence: u8,
    /// For an `approach_only` source: describe the approach in your own
    /// words, never copy the code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
}

/// A matching definition, with what ranking and the qualified lookup need.
struct Found {
    role: Role,
    /// The SCIP symbol string.
    id: String,
    /// The source's name, for ordering.
    source: String,
    /// The file's path, for ordering.
    path: String,
    /// The first and last line, compared as numbers, for ordering.
    lines: (u32, u32),
    definition: Definition,
}

impl Store {
    /// Every definition of `symbol` in the corpus.
    ///
    /// An exact, case-sensitive match of the name as written comes first.
    /// Only when nothing has that name, a dotted name such as
    /// `Client.callback` matches the definitions whose descriptors inside
    /// their file end with those names in that order
    /// (`Client#callback().`). Several matches are all returned, never one
    /// guess: by role (source, then docs, examples and tests), then by
    /// source, path, starting and ending line, and symbol ID, at most
    /// [`MAX_SEARCH_LIMIT`] of them.
    ///
    /// A symbol that is empty or only whitespace is [`Error::EmptyQuery`],
    /// and one with no match is [`Error::NoSuchSymbol`], with the names
    /// that differ from it only in case, `_` or `-`. An index older than
    /// its maximum age is [`Error::StaleIndex`] unless `allow_stale` is set.
    pub fn definition(&self, symbol: &str, allow_stale: bool) -> Result<Definitions> {
        let name = symbol.trim();
        if name.is_empty() {
            return Err(Error::EmptyQuery);
        }
        self.check_fresh(allow_stale)?;
        let mut found = self.named(name)?;
        let parts = qualified(name);
        // The name the qualified lookup and the candidates go by.
        let last = parts
            .as_ref()
            .and_then(|p| p.last().copied())
            .unwrap_or(name);
        if found.is_empty()
            && let Some(parts) = &parts
        {
            found = self.named(last)?;
            found.retain(|f| {
                names_in_file(&f.id).is_some_and(|names| {
                    names.len() >= parts.len()
                        && names[names.len() - parts.len()..].iter().eq(parts.iter())
                })
            });
        }
        if found.is_empty() {
            return Err(Error::NoSuchSymbol {
                symbol: name.into(),
                candidates: self.similar_names(last)?,
            });
        }
        // Tuples compare field by field, so this is role, then source,
        // path and lines; the lines are numbers, so `#L82` comes before
        // `#L116`, and the ID makes the order total.
        found.sort_by(|a, b| {
            (rank(a.role), &a.source, &a.path, a.lines, &a.id).cmp(&(
                rank(b.role),
                &b.source,
                &b.path,
                b.lines,
                &b.id,
            ))
        });
        let total = found.len();
        let limit = usize::try_from(MAX_SEARCH_LIMIT).unwrap_or(usize::MAX);
        let results: Vec<Definition> = found
            .into_iter()
            .take(limit)
            .map(|f| f.definition)
            .collect();
        Ok(Definitions {
            symbol: symbol.into(),
            ambiguous: results.len() > 1,
            total,
            results,
        })
    }

    /// The definitions whose name as written is `name`, found through the
    /// `symbol_name` index.
    fn named(&self, name: &str) -> Result<Vec<Found>> {
        let mut stmt = self.conn.prepare_cached(DEFINITIONS)?;
        let rows = stmt.query_map([name], |row| {
            let path: String = row.get(4)?;
            let source: String = row.get(6)?;
            let revision: String = row.get(7)?;
            let text: String = row.get(10)?;
            let role = stored_role(row, 14)?;
            let (snippet, snippet_truncated) = snippet(&text);
            let provider: String = row.get(12)?;
            let local_id: Option<String> = row.get(13)?;
            let (providers, confidence) = provenance(&provider, local_id.as_deref());
            let license_class: Option<String> = row.get(8)?;
            let start: u32 = row.get(2)?;
            let end: u32 = row.get(3)?;
            let definition = Definition {
                citation: code_citation(&source, &revision, &path, start, end),
                symbol: row.get(11)?,
                id: row.get(0)?,
                kind: row.get(1)?,
                role: role.as_str(),
                instruction: copy_instruction(license_class.as_deref()),
                license_class,
                indexed_at: row.get(9)?,
                dirty: row.get(5)?,
                snippet,
                snippet_truncated,
                providers,
                confidence,
            };
            Ok(Found {
                role,
                id: row.get(0)?,
                source,
                path,
                lines: (start, end),
                definition,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The names `definition` could find that differ from `name` only in
    /// case, `_` or `-`, sorted: symbols with a chunk, in a current source.
    pub(super) fn similar_names(&self, name: &str) -> Result<Vec<String>> {
        self.similar(name, SIMILAR_NAMES)
    }

    /// The names the graph tools could find that differ from `name` only in
    /// case, `_` or `-`: every symbol in a current source, SCIP-only ones
    /// included.
    pub(super) fn similar_graph_names(&self, name: &str) -> Result<Vec<String>> {
        self.similar(name, SIMILAR_GRAPH_NAMES)
    }

    /// The names `sql` finds for `name`'s key, at most [`MAX_CANDIDATES`].
    fn similar(&self, name: &str, sql: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let limit = i64::try_from(MAX_CANDIDATES).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![name_key(name), limit], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// At most `?2` distinct names with a chunk in a current source whose name
/// key is `?1`, sorted, found by the `symbol_name_key` index.
pub(super) const SIMILAR_NAMES: &str = "SELECT DISTINCT sym.display_name FROM symbol sym
     JOIN document d ON d.id = sym.document_id
     JOIN source s ON s.id = d.source_id
     WHERE sym.name_key = ?1 AND s.is_current
       AND EXISTS (SELECT 1 FROM chunk c WHERE c.symbol_id = sym.id)
     ORDER BY sym.display_name LIMIT ?2";

/// The same over every symbol in a current source, SCIP-only ones included,
/// except parameters and type parameters, which name lookup leaves out.
const SIMILAR_GRAPH_NAMES: &str = "SELECT DISTINCT sym.display_name FROM symbol sym
     JOIN document d ON d.id = sym.document_id
     JOIN source s ON s.id = d.source_id
     WHERE sym.name_key = ?1 AND s.is_current
       AND substr(sym.id, -1) NOT IN (')', ']')
     ORDER BY sym.display_name LIMIT ?2";

/// The definitions with one name as written, `?1`. A symbol's lines are its
/// chunk's, which the index run wrote with it.
const DEFINITIONS: &str = "SELECT sym.id, coalesce(sym.kind, c.kind), c.start_line, c.end_line,
       d.path, d.dirty, s.name, s.revision, s.license_class, s.indexed_at,
       coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line)),
       sym.display_name, sym.provider, sym.local_id, d.role
     FROM symbol sym
     JOIN chunk c ON c.symbol_id = sym.id
     JOIN document d ON d.id = sym.document_id
     LEFT JOIN document_text t ON t.document_id = d.id
     JOIN source s ON s.id = d.source_id
     WHERE sym.display_name = ?1 AND s.is_current";

/// Where a role's definitions come in the results: the code an agent is
/// asked to use first, then what describes it, then what exercises it.
pub(super) fn rank(role: Role) -> u8 {
    match role {
        Role::Source => 0,
        Role::Docs => 1,
        Role::Example => 2,
        Role::Test => 3,
        Role::Spec => 4,
    }
}

/// The names of a dotted symbol such as `Client.callback`, outermost
/// first, or `None` when it has no dot or an empty name between dots.
pub(super) fn qualified(symbol: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = symbol.split('.').collect();
    (parts.len() > 1 && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

/// The names a symbol ID's descriptors give inside its file, outermost
/// first: `["Client", "callback"]` for
/// ``codecite . app . src/`client.rs`/Client#callback().``, and
/// `["impl", "Client", "validate"]` for rust-analyzer's
/// ``rust-analyzer cargo app 0.1.0 client/impl#[Client]validate().``.
/// Namespaces (a path segment, a module) and parameters are left out; a
/// type parameter's name counts, since rust-analyzer names an `impl` block
/// by its type that way, except a trait impl's trait: `impl#[Foo][Iterator]`
/// gives `["impl", "Foo"]`. `None` when the ID is neither the form an index
/// run writes nor a global SCIP symbol.
pub(super) fn names_in_file(id: &str) -> Option<Vec<String>> {
    descriptor_names(id, false)
}

/// The name a SCIP symbol's last descriptor gives, namespaces included:
/// `validate` for ``… client/impl#[Client]validate().``, `client` for
/// ``… client/``. `None` for a local symbol or one that isn't a SCIP
/// symbol string.
pub fn symbol_name(id: &str) -> Option<String> {
    descriptor_names(id, true)?.pop()
}

/// The names a symbol ID's descriptors give, outermost first, with or
/// without its namespaces' names.
fn descriptor_names(id: &str, namespaces: bool) -> Option<Vec<String>> {
    let mut descriptors = if let Some(rest) = id.strip_prefix("codecite . ") {
        // The source's name doubles its spaces, so a single space ends it.
        let end = field_end(rest)?;
        rest[end..].strip_prefix(" . ")?
    } else {
        // `<scheme> <manager> <package> <version> <descriptors>`; a local
        // symbol has none.
        if id.starts_with("local ") {
            return None;
        }
        let mut rest = id;
        for _ in 0..4 {
            let end = field_end(rest)?;
            rest = &rest[end + 1..];
        }
        rest
    };
    let mut names = Vec::new();
    // rust-analyzer writes a trait impl as `impl#[Type][Trait]`: the
    // type's name counts, the trait's doesn't, so `Type.method` matches.
    // `Impl::Type` is set right after `impl#`, `Impl::Trait` right after
    // its first type parameter.
    #[derive(PartialEq)]
    enum Impl {
        None,
        Type,
        Trait,
    }
    let mut after_impl = Impl::None;
    while !descriptors.is_empty() {
        if let Some(rest) = descriptors.strip_prefix('[') {
            let (name, after) = descriptor_name(rest)?;
            if after_impl != Impl::Trait {
                names.push(name);
            }
            after_impl = match after_impl {
                Impl::Type => Impl::Trait,
                _ => Impl::None,
            };
            descriptors = after.strip_prefix(']')?;
            continue;
        }
        after_impl = Impl::None;
        if let Some(rest) = descriptors.strip_prefix('(') {
            let (_, after) = descriptor_name(rest)?;
            descriptors = after.strip_prefix(')')?;
            continue;
        }
        let (name, after) = descriptor_name(descriptors)?;
        // `/` ends a path segment or namespace, `#` a type, `.` a term,
        // `:` a meta, `!` a macro, and `().` or `(+1).` a method.
        let (suffix, in_file) = match after.chars().next()? {
            '/' => (1, namespaces),
            '#' | '.' | ':' | '!' => (1, true),
            '(' => (after.find(").")? + 2, true),
            _ => return None,
        };
        if name == "impl" && after.starts_with('#') {
            after_impl = Impl::Type;
        }
        if in_file {
            names.push(name);
        }
        descriptors = &after[suffix..];
    }
    Some(names)
}

/// Where the first field of a SCIP symbol ends: its first single space,
/// since a space inside a field is written twice.
fn field_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    loop {
        let (i, c) = chars.next()?;
        if c == ' ' {
            if chars.peek().is_some_and(|&(_, c)| c == ' ') {
                chars.next();
            } else {
                return Some(i);
            }
        }
    }
}

/// The name at the start of `text`, bare or in backticks with any backtick
/// doubled, and the text after it.
fn descriptor_name(text: &str) -> Option<(String, &str)> {
    if let Some(mut rest) = text.strip_prefix('`') {
        let mut name = String::new();
        loop {
            let tick = rest.find('`')?;
            name.push_str(&rest[..tick]);
            rest = &rest[tick + 1..];
            match rest.strip_prefix('`') {
                Some(more) => {
                    name.push('`');
                    rest = more;
                }
                None => return Some((name, rest)),
            }
        }
    }
    let bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '$');
    let end = text.find(|c: char| !bare(c)).unwrap_or(text.len());
    (end > 0).then(|| (text[..end].to_owned(), &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkRecord, DocumentRecord, ReadOptions, SourceRecord, SymbolRecord};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    /// A client with a method, and a test and an example with a function of
    /// the same name.
    const CLIENT: &str = "pub struct Client;\n\nimpl Client {\n    pub fn callback(&self) {\n        run();\n    }\n}\n";
    const SERVER: &str = "impl Server {\n    pub fn callback(&self) {}\n}\n";
    const FREE: &str = "fn callback() {\n    assert!(true);\n}\n";

    /// One definition in a file: `(descriptor, name, kind, lines)`.
    type Def<'a> = (&'a str, &'a str, &'a str, (u32, u32));

    fn file<'a>(path: &'a str, text: &'a str, defs: &[Def<'a>]) -> DocumentRecord<'a> {
        let chunks = defs
            .iter()
            .map(|&(descriptor, name, kind, (start, end))| ChunkRecord {
                kind: if kind == "struct" {
                    "class"
                } else {
                    "function"
                },
                start_line: start,
                end_line: end,
                text: span(text, start, end),
                number: None,
                anchor: None,
                title: None,
                parent: None,
                strength: &[],
                symbol: Some(SymbolRecord {
                    id: format!("codecite . app . {}/{descriptor}", path_descriptors(path)),
                    display_name: name,
                    kind,
                }),
            })
            .collect();
        DocumentRecord {
            path,
            language: Some("rust"),
            content_hash: path.as_bytes(),
            size_bytes: 1,
            dirty: path.starts_with("tests/"),
            text: Some(text),
            chunks,
        }
    }

    /// Lines `start` to `end` of `text`, from 1, without the last newline.
    fn span(text: &str, start: u32, end: u32) -> &str {
        let offset = |line: u32| -> usize {
            text.split_inclusive('\n')
                .take(line as usize)
                .map(str::len)
                .sum()
        };
        text[offset(start - 1)..offset(end)].trim_end_matches('\n')
    }

    /// A path's segments as descriptors: `src/`client.rs``.
    fn path_descriptors(path: &str) -> String {
        let segments: Vec<String> = path
            .split('/')
            .map(|s| {
                if s.contains('.') {
                    format!("`{s}`")
                } else {
                    s.to_owned()
                }
            })
            .collect();
        segments.join("/")
    }

    fn fixture() -> (tempfile::TempDir, Store) {
        fixture_licensed(Some("adapt"))
    }

    /// The fixture, its one source of `license_class`, or of none.
    fn fixture_licensed(license_class: Option<&str>) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: "/src/app",
                revision: HEAD,
                license_spdx: Some("MIT"),
                license_class,
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let docs = [
            file(
                "tests/client.rs",
                FREE,
                &[("callback().", "callback", "function", (1, 3))],
            ),
            file(
                "src/client.rs",
                CLIENT,
                &[
                    ("Client#", "Client", "struct", (1, 1)),
                    ("Client#callback().", "callback", "method", (4, 6)),
                ],
            ),
            file(
                "examples/demo.rs",
                FREE,
                &[("callback().", "callback", "function", (1, 3))],
            ),
            file(
                "src/server.rs",
                SERVER,
                &[("Server#callback().", "callback", "method", (2, 2))],
            ),
        ];
        for doc in &docs {
            store.write_document(app, doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    fn citations(found: &Definitions) -> Vec<&str> {
        found.results.iter().map(|r| r.citation.as_str()).collect()
    }

    #[test]
    fn a_unique_symbol_has_one_cited_definition() {
        let (_dir, store) = fixture();
        let found = store.definition("Client", false).unwrap();
        assert_eq!(found.symbol, "Client");
        assert!(!found.ambiguous);
        assert_eq!(found.total, 1);
        let def = &found.results[0];
        assert_eq!(def.citation, format!("app@{HEAD}:src/client.rs#L1"));
        assert_eq!(def.symbol, "Client");
        assert_eq!(def.id, "codecite . app . src/`client.rs`/Client#");
        assert_eq!(def.kind, "struct");
        assert_eq!(def.role, "source");
        assert_eq!(def.license_class.as_deref(), Some("adapt"));
        assert!(!def.dirty);
        assert_eq!(def.snippet, "pub struct Client;");
        assert_eq!(def.providers, ["treesitter"]);
        assert_eq!(def.confidence, 2);
        let json = serde_json::to_value(&found).unwrap();
        let keys: Vec<&String> = json["results"][0].as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "citation",
                "confidence",
                "dirty",
                "id",
                "indexed_at",
                "kind",
                "license_class",
                "providers",
                "role",
                "snippet",
                "snippet_truncated",
                "symbol"
            ]
        );
    }

    #[test]
    fn an_ambiguous_symbol_returns_every_definition_in_a_fixed_order() {
        let (_dir, store) = fixture();
        let found = store.definition("callback", false).unwrap();
        assert!(found.ambiguous);
        assert_eq!(found.total, 4);
        assert_eq!(
            citations(&found),
            [
                format!("app@{HEAD}:src/client.rs#L4-L6"),
                format!("app@{HEAD}:src/server.rs#L2"),
                format!("app@{HEAD}:examples/demo.rs#L1-L3"),
                format!("app@{HEAD}:tests/client.rs#L1-L3"),
            ]
        );
        let roles: Vec<&str> = found.results.iter().map(|r| r.role).collect();
        assert_eq!(roles, ["source", "source", "example", "test"]);
        assert!(found.results[3].dirty);
        // The same corpus always gives the same order.
        assert_eq!(store.definition("callback", false).unwrap(), found);
    }

    #[test]
    fn each_citation_reads_back_the_definition() {
        let (_dir, store) = fixture();
        for def in store.definition("callback", false).unwrap().results {
            let read = store.read(&def.citation, &ReadOptions::default()).unwrap();
            assert_eq!(read.text, def.snippet, "{}", def.citation);
        }
    }

    #[test]
    fn a_dotted_name_matches_the_descriptors_it_ends_with() {
        let (_dir, store) = fixture();
        let found = store.definition("Client.callback", false).unwrap();
        assert_eq!(found.symbol, "Client.callback");
        assert!(!found.ambiguous);
        assert_eq!(
            citations(&found),
            [format!("app@{HEAD}:src/client.rs#L4-L6")]
        );
        assert_eq!(found.results[0].symbol, "callback");
        let err = store.definition("Other.callback", false).unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchSymbol { candidates, .. } if candidates == &["callback"]),
            "{err:?}"
        );
        // A path segment is not a name in the file.
        assert!(store.definition("client.callback", false).is_err());
    }

    #[test]
    fn a_missing_symbol_is_an_error_naming_close_names() {
        let (_dir, store) = fixture();
        let err = store.definition("call_back", false).unwrap_err();
        assert_eq!(err.kind(), "no_such_symbol");
        assert_eq!(err.candidates(), ["callback"]);
        // The exact match is case-sensitive.
        let err = store.definition("client", false).unwrap_err();
        assert_eq!(err.candidates(), ["Client"]);
        let err = store.definition("nothing", false).unwrap_err();
        assert!(err.candidates().is_empty(), "{err:?}");
        for empty in ["", "   "] {
            let err = store.definition(empty, false).unwrap_err();
            assert!(matches!(err, Error::EmptyQuery), "{empty:?}: {err:?}");
        }
    }

    #[test]
    fn a_stale_index_is_refused_unless_allowed() {
        let (dir, store) = fixture();
        rusqlite::Connection::open(dir.path().join("demo.db"))
            .unwrap()
            // Age decides only for a git (or document) source.
            .execute_batch(
                "UPDATE meta SET value = '2026-01-01T00:00:00Z' WHERE key = 'indexed_at';
                 UPDATE source SET kind = 'git';",
            )
            .unwrap();
        let err = store.definition("Client", false).unwrap_err();
        assert!(matches!(err, Error::StaleIndex { .. }), "{err:?}");
        assert_eq!(store.definition("Client", true).unwrap().total, 1);
    }

    #[test]
    fn at_most_50_are_returned_with_the_full_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: "/src/app",
                revision: HEAD,
                license_spdx: None,
                license_class: Some("adapt"),
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let paths: Vec<String> = (0..60).map(|i| format!("src/m{i:02}.rs")).collect();
        for path in &paths {
            let doc = file(
                path,
                FREE,
                &[("callback().", "callback", "function", (1, 3))],
            );
            store.write_document(app, &doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let found = store.definition("callback", false).unwrap();
        assert_eq!(found.total, 60);
        assert_eq!(found.results.len(), 50);
        assert!(found.results[0].citation.contains(":src/m00.rs#"));
        assert!(found.results[49].citation.contains(":src/m49.rs#"));
    }

    /// A store holding `docs` in one current source, `app`.
    fn store_with(docs: &[DocumentRecord<'_>]) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: "/src/app",
                revision: HEAD,
                license_spdx: None,
                license_class: Some("adapt"),
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        for doc in docs {
            store.write_document(app, doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    #[test]
    fn definitions_in_one_file_come_in_line_order() {
        let text: String = (1..=120).map(|i| format!("line {i}\n")).collect();
        // Written constructor first, so neither write order nor citation
        // text ("116" < "82") gives line order.
        let doc = file(
            "src/TokenEndpoint.java",
            &text,
            &[
                (
                    "TokenEndpoint#`<init>`().",
                    "TokenEndpoint",
                    "method",
                    (116, 118),
                ),
                ("TokenEndpoint#", "TokenEndpoint", "struct", (82, 120)),
            ],
        );
        let (_dir, store) = store_with(&[doc]);
        let found = store.definition("TokenEndpoint", false).unwrap();
        assert_eq!(
            citations(&found),
            [
                format!("app@{HEAD}:src/TokenEndpoint.java#L82-L120"),
                format!("app@{HEAD}:src/TokenEndpoint.java#L116-L118"),
            ]
        );
    }

    #[test]
    fn single_digit_lines_come_before_double_digit_ones() {
        let text: String = (1..=12).map(|i| format!("line {i}\n")).collect();
        let doc = file(
            "src/lib.rs",
            &text,
            &[
                ("b().", "run", "function", (10, 10)),
                ("a().", "run", "function", (9, 9)),
            ],
        );
        let (_dir, store) = store_with(&[doc]);
        let found = store.definition("run", false).unwrap();
        assert_eq!(
            citations(&found),
            [
                format!("app@{HEAD}:src/lib.rs#L9"),
                format!("app@{HEAD}:src/lib.rs#L10"),
            ]
        );
    }

    #[test]
    fn equal_places_fall_back_to_the_symbol_id() {
        let doc = file(
            "src/lib.rs",
            FREE,
            &[
                ("b().", "callback", "function", (1, 3)),
                ("a().", "callback", "function", (1, 3)),
            ],
        );
        let (_dir, store) = store_with(&[doc]);
        let found = store.definition("callback", false).unwrap();
        let ids: Vec<&str> = found.results.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "codecite . app . src/`lib.rs`/a().",
                "codecite . app . src/`lib.rs`/b().",
            ]
        );
        assert_eq!(store.definition("callback", false).unwrap(), found);
    }

    #[test]
    fn both_lookups_go_through_the_name_index() {
        let (_dir, store) = fixture();
        let mut stmt = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {DEFINITIONS}"))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(["callback"], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        // The symbol table is searched first, by name, and nothing is
        // scanned.
        assert!(
            plan[0].contains("sym USING INDEX symbol_name (display_name=?)"),
            "{plan:?}"
        );
        assert!(
            plan.iter().all(|step| !step.starts_with("SCAN")),
            "{plan:?}"
        );
    }

    #[test]
    fn descriptors_give_the_names_inside_the_file() {
        let names = |id: &str| names_in_file(id);
        assert_eq!(
            names("codecite . app . src/`client.rs`/Client#callback()."),
            Some(vec!["Client".into(), "callback".into()])
        );
        assert_eq!(
            names("codecite . my  repo . `a``b`/c/Client#`new thing`(+1)."),
            Some(vec!["Client".into(), "new thing".into()])
        );
        assert_eq!(
            names("codecite . app . `main.py`/outer().inner().LIMIT."),
            Some(vec!["outer".into(), "inner".into(), "LIMIT".into()])
        );
        assert_eq!(
            names("rust-analyzer cargo app 0.1.0 client/impl#[Client]validate()."),
            Some(vec!["impl".into(), "Client".into(), "validate".into()])
        );
        // A trait impl names the type, then the trait, which isn't in the
        // file's names: `Foo.into_iter` must find the method.
        assert_eq!(
            names("rust-analyzer cargo app 0.1.0 impl#[Foo][IntoIterator]into_iter()."),
            Some(vec!["impl".into(), "Foo".into(), "into_iter".into()])
        );
        assert_eq!(
            names("rust-analyzer cargo app 0.1.0 a/impl#[Foo][`Iterator`]Item#"),
            Some(vec!["impl".into(), "Foo".into(), "Item".into()])
        );
        assert_eq!(
            names("scip-python python my  pkg 1.0 `app.client`/Client#run().(self)"),
            Some(vec!["Client".into(), "run".into()])
        );
        assert_eq!(
            names("scip-typescript npm . . src/`util.ts`/debug!"),
            Some(vec!["debug".into()])
        );
        assert_eq!(
            symbol_name("rust-analyzer cargo app 0.1.0 client/"),
            Some("client".into())
        );
        assert_eq!(
            symbol_name("rust-analyzer cargo app 0.1.0 client/impl#[Client]validate()."),
            Some("validate".into())
        );
        assert_eq!(symbol_name("local 3"), None);
        for bad in [
            "scip . app",
            "codecite . app",
            "codecite . app . a/b",
            "local 1",
            "rust-analyzer cargo app 0.1.0 a/b[T",
        ] {
            assert_eq!(names(bad), None, "{bad}");
        }
        assert_eq!(
            qualified("Client.callback"),
            Some(vec!["Client", "callback"])
        );
        for not in ["callback", ".callback", "Client.", "a..b"] {
            assert_eq!(qualified(not), None, "{not}");
        }
    }

    #[test]
    fn approach_only_code_comes_with_the_instruction_not_to_copy_it() {
        use crate::{
            APPROACH_ONLY_INSTRUCTION, CiteOptions, GrepQuery, QUOTE_INSTRUCTION, ReadOptions,
            SearchQuery,
        };
        for (class, expected) in [
            (Some("approach_only"), Some(APPROACH_ONLY_INSTRUCTION)),
            (Some("adapt"), None),
            // A quote source's snippets carry none; its text is quoted
            // from `read`, whose instruction says how.
            (Some("quote"), None),
            // A source with no class carries no instruction.
            (None, None),
        ] {
            let class_name = class.unwrap_or("none");
            let (_dir, store) = fixture_licensed(class);
            let def = &store.definition("Client", false).unwrap().results[0];
            assert_eq!(
                def.instruction.as_deref(),
                expected,
                "{class_name} definition"
            );
            let search = store
                .search(&SearchQuery {
                    text: "callback",
                    language: None,
                    path: None,
                    only: None,
                    limit: 5,
                    allow_stale: false,
                })
                .unwrap();
            assert!(!search.is_empty());
            for hit in &search {
                assert_eq!(hit.instruction.as_deref(), expected, "{class_name} search");
            }
            let grep = store
                .grep(&GrepQuery {
                    pattern: "callback",
                    fixed: true,
                    ignore_case: false,
                    language: None,
                    path: None,
                    only: None,
                    limit: 5,
                    allow_stale: false,
                })
                .unwrap();
            assert!(!grep.is_empty());
            for found in &grep {
                assert_eq!(found.instruction.as_deref(), expected, "{class_name} grep");
            }
            // The field is left out of the JSON when there is none.
            let json = serde_json::to_value(def).unwrap();
            assert_eq!(json.get("instruction").is_some(), expected.is_some());
            // So is the class, for a source that has none.
            let has_class = |value: serde_json::Value| value.get("license_class").is_some();
            assert_eq!(has_class(json), class.is_some(), "{class_name} definition");
            assert_eq!(
                has_class(serde_json::to_value(&search[0]).unwrap()),
                class.is_some(),
                "{class_name} search"
            );
            assert_eq!(
                has_class(serde_json::to_value(&grep[0]).unwrap()),
                class.is_some(),
                "{class_name} grep"
            );
            let options = ReadOptions {
                max_lines: 80,
                allow_stale: false,
            };
            let read = store.read(&def.citation, &options).unwrap();
            let cite = store
                .cite(&def.citation, &CiteOptions { allow_stale: false })
                .unwrap();
            assert_eq!(
                has_class(serde_json::to_value(&read).unwrap()),
                class.is_some(),
                "{class_name} read"
            );
            assert_eq!(
                has_class(serde_json::to_value(&cite).unwrap()),
                class.is_some(),
                "{class_name} cite"
            );
            if class == Some("quote") {
                assert_eq!(read.instruction.as_deref(), Some(QUOTE_INSTRUCTION));
                assert_eq!(cite.instruction.as_deref(), Some(QUOTE_INSTRUCTION));
                continue;
            }
            assert_eq!(read.instruction.as_deref(), expected, "{class_name} read");
            assert_eq!(cite.instruction.as_deref(), expected, "{class_name} cite");
        }
    }

    /// A source whose globs make `spec/` its tests, so `spec/client.rs`
    /// is a test though no convention says so, and `tests/client.rs` is
    /// source.
    fn globbed() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let globs = crate::RoleGlobs {
            test: Some(vec!["spec/**".into()]),
            ..crate::RoleGlobs::default()
        };
        let app = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: "/src/app",
                revision: HEAD,
                license_spdx: Some("MIT"),
                license_class: Some("adapt"),
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: Some(&globs),
            })
            .unwrap();
        for doc in [
            file(
                "spec/client.rs",
                FREE,
                &[("callback().", "callback", "function", (1, 3))],
            ),
            file(
                "tests/client.rs",
                SERVER,
                &[("Server#callback().", "callback", "method", (2, 2))],
            ),
        ] {
            store.write_document(app, &doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    #[test]
    fn every_reader_reports_the_role_a_sources_globs_gave() {
        let (_dir, store) = globbed();
        let found = store.definition("callback", false).unwrap();
        let roles: Vec<(&str, &str)> = found
            .results
            .iter()
            .map(|r| (r.citation.as_str(), r.role))
            .collect();
        // The source definition sorts first though its path sorts last.
        assert_eq!(
            roles,
            [
                (format!("app@{HEAD}:tests/client.rs#L2").as_str(), "source"),
                (format!("app@{HEAD}:spec/client.rs#L1-L3").as_str(), "test"),
            ]
        );
        let hits = store
            .search(&crate::SearchQuery {
                text: "callback",
                language: None,
                path: Some("spec/*"),
                only: None,
                limit: 10,
                allow_stale: false,
            })
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.role == "test"), "{hits:?}");
        let lines = store
            .grep(&crate::GrepQuery {
                pattern: "callback",
                fixed: true,
                ignore_case: false,
                language: None,
                path: None,
                only: None,
                limit: 50,
                allow_stale: false,
            })
            .unwrap();
        let roles: Vec<(&str, &str)> = lines
            .iter()
            .map(|m| (m.citation.as_str(), m.role))
            .collect();
        assert_eq!(
            roles,
            [
                (format!("app@{HEAD}:spec/client.rs#L1").as_str(), "test"),
                (format!("app@{HEAD}:tests/client.rs#L2").as_str(), "source"),
            ]
        );
    }
}
