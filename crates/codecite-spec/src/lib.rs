//! The spec adapter for codecite. A fetched page is a generic document by
//! default; a document source with `adapter = "spec"` in the manifest goes
//! through this crate instead. It holds what only specs have: the HTML
//! renderer and the RFC and OpenID parsers with their relations and step
//! splitting, BCP 14 requirement detection, the spec citation forms people
//! write (`RFC 6749 §4.1`, aliases, Markdown links to spec sections),
//! superseded-by, `requirements` and `diff`.
//!
//! Numbered sections themselves, which specs and guidance share, stay in
//! `codecite-core`: the schema, the canonical section citation, and reading
//! and citing it. This crate depends on `codecite-core` alone and reads the
//! store through its public API.

pub mod html;

mod parse;
pub use parse::{
    SpecDocument, SpecError, SpecFormat, SpecRelations, SpecSection, SpecStep, line_number,
    split_spec,
};

mod keyword;
pub use keyword::requirement_keywords;

mod normative;
pub use normative::{
    Level, NormativeStatement, StatementKind, normative_level, normative_statements,
};

mod diff;
pub use diff::{DiffOptions, DiffResult, VersionChange, diff};

mod requirements;
pub use requirements::{
    Requirement, RequirementSection, Requirements, RequirementsOptions, requirements,
    requirements_on,
};

mod written;
pub use written::{SpecAliases, SpecReference};

mod read;
pub use read::read;

mod cite;
pub use cite::cite;
