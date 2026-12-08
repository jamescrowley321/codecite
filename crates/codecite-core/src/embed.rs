//! The seam between indexing or search and an embedding model. The model
//! itself lives in `codecite-embed`, behind the `embeddings` feature, so a
//! build without it carries no model code.

use crate::{Error, Result};

/// How search ranks a corpus: the manifest's `retrieval` field, recorded
/// in the corpus by the index run so every command that searches it
/// (`search`, `assist`, the hooks, the MCP server) ranks the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retrieval {
    /// BM25 alone, with role weights and name boosts (`"bm25"`, the
    /// default). Nothing is embedded.
    #[default]
    Bm25,
    /// The dense ranking fused with BM25's by reciprocal rank fusion
    /// (`"hybrid"`). The index run embeds every chunk.
    Hybrid,
    /// The dense ranking alone (`"dense"`). The index run embeds every
    /// chunk.
    Dense,
}

impl Retrieval {
    /// The mode's name, as the manifest spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Retrieval::Bm25 => "bm25",
            Retrieval::Hybrid => "hybrid",
            Retrieval::Dense => "dense",
        }
    }

    /// The mode `name` spells, as [`Retrieval::as_str`] writes it.
    pub fn from_name(name: &str) -> Option<Self> {
        [Retrieval::Bm25, Retrieval::Hybrid, Retrieval::Dense]
            .into_iter()
            .find(|mode| mode.as_str() == name)
    }

    /// Whether an index run with this mode embeds the corpus's chunks.
    pub fn embeds(self) -> bool {
        self != Retrieval::Bm25
    }
}

impl std::fmt::Display for Retrieval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A text embedding model that turns texts into int8 vectors.
pub trait Embed {
    /// The model's name and pinned revision, as stored beside its vectors,
    /// such as `bge-small-en-v1.5@5c38ec7`.
    fn model_id(&self) -> &str;

    /// One vector per text, in order, each quantised to int8.
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<i8>>>;
}

/// What search needs of an embedding model: which it is, and a query's
/// vector. [`model_id`](EmbedQuery::model_id) must answer without loading
/// the model, so a search that won't fuse never pays for loading it.
pub trait EmbedQuery: Send + Sync {
    /// The model's name and pinned revision, as [`Embed::model_id`].
    fn model_id(&self) -> &str;

    /// The query's int8 vector, with whatever prefix the model wants on a
    /// query.
    fn embed_query(&self, text: &str) -> Result<Vec<i8>>;
}

/// The loader a [`LazyQueryModel`] calls the first time it embeds a query.
pub type LoadQueryModel = Box<dyn Fn() -> Result<Box<dyn EmbedQuery>> + Send + Sync>;

/// A query model loaded the first time a query is embedded, then kept: a
/// search that doesn't fuse never loads it, and a process that searches
/// many times (the MCP server) loads it once. A load that fails is not
/// tried again; each query then fails to embed, and search falls back to
/// BM25.
pub struct LazyQueryModel {
    id: String,
    load: LoadQueryModel,
    loaded: std::sync::OnceLock<Option<Box<dyn EmbedQuery>>>,
}

impl LazyQueryModel {
    /// A model with id `id`, which `load` loads.
    pub fn new(id: impl Into<String>, load: LoadQueryModel) -> Self {
        LazyQueryModel {
            id: id.into(),
            load,
            loaded: std::sync::OnceLock::new(),
        }
    }
}

impl std::fmt::Debug for LazyQueryModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyQueryModel")
            .field("id", &self.id)
            .field("loaded", &self.loaded.get().map(Option::is_some))
            .finish()
    }
}

impl EmbedQuery for LazyQueryModel {
    fn model_id(&self) -> &str {
        &self.id
    }

    fn embed_query(&self, text: &str) -> Result<Vec<i8>> {
        let loaded = self.loaded.get_or_init(|| (self.load)().ok());
        match loaded {
            Some(model) => model.embed_query(text),
            None => Err(Error::Embed(
                format!("the embedding model {} could not be loaded", self.id).into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A query model that hands back the query's length.
    struct Lengths;

    impl EmbedQuery for Lengths {
        fn model_id(&self) -> &str {
            "lengths@0000000"
        }

        fn embed_query(&self, text: &str) -> Result<Vec<i8>> {
            Ok(vec![text.len() as i8])
        }
    }

    /// A lazy model whose loader counts its calls and fails when `fail`.
    fn counted(fail: bool) -> (LazyQueryModel, Arc<AtomicUsize>) {
        let loads = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&loads);
        let model = LazyQueryModel::new(
            "lengths@0000000",
            Box::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
                if fail {
                    return Err(Error::Embed("no model cache".into()));
                }
                Ok(Box::new(Lengths) as Box<dyn EmbedQuery>)
            }),
        );
        (model, loads)
    }

    #[test]
    fn a_lazy_model_loads_once_and_only_to_embed() {
        let (model, loads) = counted(false);
        assert_eq!(model.model_id(), "lengths@0000000");
        assert_eq!(
            loads.load(Ordering::SeqCst),
            0,
            "asking its id loads nothing"
        );
        assert_eq!(model.embed_query("abc").unwrap(), [3]);
        assert_eq!(model.embed_query("abcde").unwrap(), [5]);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_lazy_model_that_fails_to_load_fails_each_query_and_loads_once() {
        let (model, loads) = counted(true);
        for _ in 0..2 {
            let err = model.embed_query("abc").unwrap_err();
            assert!(matches!(err, Error::Embed(_)), "{err:?}");
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1);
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
