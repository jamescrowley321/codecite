//! The seam between indexing or search and an embedding model. The model
//! itself lives in `codecite-embed`, behind the `embeddings` feature, so a
//! build without it carries no model code.

use crate::Result;

/// A text embedding model that turns texts into int8 vectors.
pub trait Embed {
    /// The model's name and pinned revision, as stored beside its vectors,
    /// such as `bge-small-en-v1.5@5c38ec7`.
    fn model_id(&self) -> &str;

    /// One vector per text, in order, each quantised to int8.
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<i8>>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    /// A model that fails, as a broken model file would.
    struct Broken;

    impl Embed for Broken {
        fn model_id(&self) -> &str {
            "broken@0000000"
        }

        fn embed(&self, _texts: &[&str]) -> Result<Vec<Vec<i8>>> {
            Err(Error::Embed("the weights are corrupt".into()))
        }
    }

    #[test]
    fn an_embedding_failure_names_the_cause() {
        let model: &dyn Embed = &Broken;
        let err = model.embed(&["text"]).unwrap_err();
        let source = std::error::Error::source(&err).unwrap().to_string();
        assert_eq!(err.to_string(), "embedding failed");
        assert_eq!(source, "the weights are corrupt");
        assert_eq!(model.model_id(), "broken@0000000");
    }
}
