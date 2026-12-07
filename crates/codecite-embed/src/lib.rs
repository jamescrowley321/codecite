//! codecite's embedding model: bge-small-en-v1.5, pinned to one Hugging
//! Face commit with every file's sha256 in code (#109), fetched once into a
//! cache named by those hashes, re-hashed before every load, and run on the
//! CPU with candle. Vectors come out L2-normalised and quantised to int8.
//!
//! Nothing here resolves a model by name or branch, calls a hosted API or
//! needs Python. The crate is only built with codecite's `embeddings`
//! feature.

use std::io;
use std::path::PathBuf;

mod embed;
pub use embed::{Embedder, QUERY_PREFIX, TOKEN_BUDGET, dot};

mod model;
pub use model::{MAX_FILE_SIZE, MODEL, MODEL_ID, ModelFile, ModelSpec, load, load_noting};

/// A boxed error from outside this crate: a download or the tokenizer.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Why the model could not be fetched, loaded or run.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A downloaded model file does not hash to the sha256 codecite pins.
    #[error(
        "model file `{file}` from {url} has sha256 {actual}, but codecite pins {expected}; \
         the file was not cached"
    )]
    Mismatch {
        /// The file's name, such as `model.safetensors`.
        file: String,
        /// Where it was fetched from.
        url: String,
        /// The sha256 pinned in code.
        expected: String,
        /// The sha256 of the downloaded bytes.
        actual: String,
    },

    /// Downloading a model file failed: the error's source says why.
    #[error("fetching model file `{file}` from {url}")]
    Fetch {
        /// The file's name.
        file: String,
        /// Where it was fetched from.
        url: String,
        /// What the fetch function returned.
        source: Box<Error>,
    },

    /// A fetch function's own failure, as a network error or a size cap.
    /// Build it with [`Error::download`].
    #[error("download failed")]
    Download(#[source] BoxError),

    /// Reading or writing the model cache failed.
    #[error("model cache {}", path.display())]
    Cache {
        /// The cache file or directory.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },

    /// A pinned file is not what the model needs, as a config that doesn't
    /// parse or a tokenizer that doesn't load.
    #[error("model file `{file}` is unusable")]
    Unusable {
        /// The file's name.
        file: String,
        /// Why it can't be used.
        source: BoxError,
    },

    /// Tokenizing a text failed.
    #[error("tokenizing a text failed")]
    Tokenize(#[source] BoxError),

    /// The model failed to run.
    #[error("running the embedding model failed")]
    Model(#[from] candle_core::Error),
}

impl Error {
    /// Wraps a fetch function's error, such as the [`io::Error`] that
    /// `codecite_index::download` returns.
    pub fn download(source: impl Into<BoxError>) -> Self {
        Error::Download(source.into())
    }
}

/// `Result` with [`Error`] as the default error type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Lowercase hex, the form pins are written in.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}
