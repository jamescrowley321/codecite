//! Running the model: tokenize, batch by a token budget, run BERT on the
//! CPU, take the `[CLS]` vector, L2-normalise it and quantise it to int8.

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use tokenizers::{Encoding, Tokenizer, TruncationParams};

use crate::{Error, ModelSpec, Result};

/// What bge puts before a query, never before a passage, so a short
/// question lands near the passages that answer it.
pub const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";

/// The most tokens one batch holds, padding included: 4 chunks of the full
/// 512 tokens, or many more short ones. Measured against 4,096 and 8,192 on
/// the spike's 300 chunks, it was as fast and peaked at about a third of
/// 8,192's memory (see the crate's README).
pub const TOKEN_BUDGET: usize = 2_048;

/// The pinned model, loaded and ready to embed. Build it with
/// [`crate::load`].
pub struct Embedder {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
    dim: usize,
    token_budget: usize,
}

impl std::fmt::Debug for Embedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Embedder").field("dim", &self.dim).finish()
    }
}

impl Embedder {
    /// The model from its verified files: `config.json`, `tokenizer.json`
    /// and the safetensors weights.
    pub(crate) fn new(
        spec: &ModelSpec,
        config: &[u8],
        tokenizer: &[u8],
        weights: Vec<u8>,
    ) -> Result<Self> {
        let unusable = |file: &str| {
            let file = file.to_owned();
            move |source: crate::BoxError| Error::Unusable { file, source }
        };
        let config: Config =
            serde_json::from_slice(config).map_err(|e| unusable("config.json")(e.into()))?;
        let mut tokenizer = Tokenizer::from_bytes(tokenizer).map_err(unusable("tokenizer.json"))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: spec.max_tokens,
                ..TruncationParams::default()
            }))
            .map_err(unusable("tokenizer.json"))?;
        tokenizer.with_padding(None);

        let device = Device::Cpu;
        let vb = VarBuilder::from_buffered_safetensors(weights, DType::F32, &device)?;
        let model = BertModel::load(vb, &config)?;
        Ok(Embedder {
            model,
            tokenizer,
            device,
            dim: spec.dim,
            token_budget: TOKEN_BUDGET,
        })
    }

    /// The same model with batches of at most `tokens` tokens, padding
    /// included, in place of [`TOKEN_BUDGET`]: fewer trade memory for
    /// speed. A text longer than the budget still runs, alone.
    pub fn with_token_budget(mut self, tokens: usize) -> Self {
        self.token_budget = tokens;
        self
    }

    /// One int8 vector per passage, in order. A text past the model's
    /// 512 tokens is truncated, and an empty text embeds like any other.
    pub fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<i8>>> {
        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(Error::Tokenize)?;
        let lengths: Vec<usize> = encodings.iter().map(Encoding::len).collect();
        let mut vectors = vec![Vec::new(); texts.len()];
        for batch in batches(&lengths, self.token_budget) {
            let batch_encodings: Vec<&Encoding> = batch.iter().map(|&i| &encodings[i]).collect();
            for (i, vector) in batch.iter().zip(self.run(&batch_encodings)?) {
                vectors[*i] = vector;
            }
        }
        Ok(vectors)
    }

    /// Runs one batch, padded to its longest text, and returns each text's
    /// quantised `[CLS]` vector.
    fn run(&self, encodings: &[&Encoding]) -> Result<Vec<Vec<i8>>> {
        let width = encodings.iter().map(|e| e.len()).max().unwrap_or(0);
        let mut ids = Vec::with_capacity(encodings.len() * width);
        let mut mask = Vec::with_capacity(encodings.len() * width);
        for encoding in encodings {
            let pad = width - encoding.len();
            ids.extend_from_slice(encoding.get_ids());
            ids.extend(std::iter::repeat_n(0, pad));
            mask.extend(std::iter::repeat_n(1u32, encoding.len()));
            mask.extend(std::iter::repeat_n(0, pad));
        }
        let shape = (encodings.len(), width);
        let ids = Tensor::from_vec(ids, shape, &self.device)?;
        let mask = Tensor::from_vec(mask, shape, &self.device)?;
        let types = ids.zeros_like()?;
        let hidden = self.model.forward(&ids, &types, Some(&mask))?;
        // bge pools by the `[CLS]` token, the first of every sequence.
        let cls = hidden.i((.., 0))?.to_vec2::<f32>()?;
        Ok(cls.iter().map(|v| quantise(&normalise(v))).collect())
    }

    /// The int8 vector of a search query, with bge's query prefix.
    pub fn embed_query(&self, text: &str) -> Result<Vec<i8>> {
        let query = format!("{QUERY_PREFIX}{text}");
        let mut vectors = self.embed(&[&query])?;
        Ok(vectors.pop().unwrap_or_default())
    }
}

/// The dot product of two int8 vectors: their cosine similarity times
/// 127², since both were L2-normalised before quantising.
pub fn dot(a: &[i8], b: &[i8]) -> i32 {
    assert_eq!(a.len(), b.len(), "vectors of different lengths");
    a.iter()
        .zip(b)
        .map(|(&x, &y)| i32::from(x) * i32::from(y))
        .sum()
}

/// `v` scaled to unit length; a zero vector stays zero.
fn normalise(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return v.to_vec();
    }
    v.iter().map(|x| x / norm).collect()
}

/// Each component of a unit vector as `round(x * 127)`, clamped to int8.
fn quantise(v: &[f32]) -> Vec<i8> {
    v.iter()
        // The clamp keeps the cast in range, so `as` cannot wrap.
        .map(|x| (x * 127.0).round().clamp(-127.0, 127.0) as i8)
        .collect()
}

/// The texts' indices grouped into batches, shortest texts first, so that
/// each batch's padded size (its longest text times its count) stays
/// within `budget` tokens. A text longer than the budget gets a batch of
/// its own.
fn batches(lengths: &[usize], budget: usize) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|&i| lengths[i]);
    let mut batches: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for i in order {
        // Sorted ascending, so this text is the longest in the batch.
        if !current.is_empty() && lengths[i] * (current.len() + 1) > budget {
            batches.push(std::mem::take(&mut current));
        }
        current.push(i);
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

impl codecite_core::Embed for Embedder {
    fn model_id(&self) -> &str {
        crate::MODEL_ID
    }

    fn embed(&self, texts: &[&str]) -> codecite_core::Result<Vec<Vec<i8>>> {
        Embedder::embed(self, texts).map_err(|e| codecite_core::Error::Embed(Box::new(e)))
    }
}

impl codecite_core::EmbedQuery for Embedder {
    fn model_id(&self) -> &str {
        crate::MODEL_ID
    }

    fn embed_query(&self, text: &str) -> codecite_core::Result<Vec<i8>> {
        Embedder::embed_query(self, text).map_err(|e| codecite_core::Error::Embed(Box::new(e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_multiplies_and_sums() {
        assert_eq!(dot(&[1, -2, 3], &[4, 5, -6]), 4 - 10 - 18);
        assert_eq!(dot(&[127; 384], &[127; 384]), 127 * 127 * 384);
        assert_eq!(dot(&[-128; 384], &[-128; 384]), 128 * 128 * 384);
        assert_eq!(dot(&[], &[]), 0);
    }

    #[test]
    #[should_panic(expected = "vectors of different lengths")]
    fn dot_refuses_vectors_of_different_lengths() {
        dot(&[1, 2], &[1]);
    }

    #[test]
    fn quantising_rounds_and_clamps() {
        assert_eq!(
            quantise(&[1.0, -1.0, 0.0, 0.5, -0.5, 0.004, 1.5]),
            vec![127, -127, 0, 64, -64, 1, 127]
        );
    }

    #[test]
    fn batches_stay_within_the_token_budget_and_keep_every_text() {
        let lengths = [
            512, 3, 512, 40, 2, 512, 7, 300, 512, 512, 512, 512, 512, 512, 512, 512, 512, 512, 512,
            512, 512, 512,
        ];
        let batches = batches(&lengths, TOKEN_BUDGET);
        let mut seen: Vec<usize> = batches.iter().flatten().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..lengths.len()).collect::<Vec<_>>());
        for batch in &batches {
            let longest = batch.iter().map(|&i| lengths[i]).max().unwrap();
            assert!(longest * batch.len() <= TOKEN_BUDGET, "{batch:?}");
        }
        // Short texts share a batch instead of one each.
        assert!(batches.len() < lengths.len());
    }

    #[test]
    fn a_text_longer_than_the_budget_gets_a_batch_of_its_own() {
        assert_eq!(batches(&[10, 20], 15), vec![vec![0], vec![1]]);
        assert_eq!(batches(&[], 15), Vec::<Vec<usize>>::new());
    }

    /// The model in `CODECITE_EMBED_MODEL_DIR`, a cache [`crate::load`]
    /// filled; the tests that need it are ignored unless it is set.
    fn embedder() -> Embedder {
        let dir = std::env::var_os("CODECITE_EMBED_MODEL_DIR")
            .expect("set CODECITE_EMBED_MODEL_DIR to a model cache to run this test");
        let offline = |url: &str| -> Result<Vec<u8>> { panic!("{url} is not cached") };
        crate::load(std::path::Path::new(&dir), &offline).unwrap()
    }

    #[test]
    #[ignore = "needs the model: set CODECITE_EMBED_MODEL_DIR"]
    fn embedding_is_deterministic() {
        let model = embedder();
        let texts = [
            "fn main() { println!(\"hello\"); }",
            "a second, longer passage of plain prose",
        ];
        let first = model.embed(&texts).unwrap();
        let again = model.embed(&texts).unwrap();
        assert_eq!(first, again);
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|v| v.len() == 384));
        // Alone or in a batch with other texts, a text embeds the same.
        let alone = model.embed(&texts[..1]).unwrap();
        let close = dot(&alone[0], &first[0]);
        assert!(close >= dot(&first[0], &first[0]) * 99 / 100, "{close}");
        assert_eq!(
            model.embed_query("x").unwrap(),
            model.embed_query("x").unwrap()
        );
    }

    #[test]
    #[ignore = "needs the model: set CODECITE_EMBED_MODEL_DIR"]
    fn a_matching_passage_scores_above_an_unrelated_one() {
        let model = embedder();
        let json = "def load_config(path):\n    \"\"\"Read the settings file.\"\"\"\n    with open(path) as f:\n        return json.load(f)\n";
        let socket = "def connect(host, port):\n    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\n    sock.connect((host, port))\n    return sock\n";
        let passages = model.embed(&[json, socket]).unwrap();
        let query = model.embed_query("parse a JSON config file").unwrap();
        let (to_json, to_socket) = (dot(&query, &passages[0]), dot(&query, &passages[1]));
        assert!(to_json > to_socket, "json {to_json} vs socket {to_socket}");
    }

    #[test]
    #[ignore = "needs the model: set CODECITE_EMBED_MODEL_DIR"]
    fn an_over_long_chunk_is_truncated_not_rejected() {
        let model = embedder();
        let long = "token ".repeat(5_000);
        let head = "token ".repeat(600);
        let vectors = model.embed(&[&long, &head]).unwrap();
        assert_eq!(vectors[0].len(), 384);
        // Past 512 tokens nothing is read, so both texts embed the same.
        assert_eq!(vectors[0], vectors[1]);
    }

    #[test]
    #[ignore = "needs the model: set CODECITE_EMBED_MODEL_DIR"]
    fn an_empty_text_embeds_without_panic() {
        let model = embedder();
        let vectors = model.embed(&["", "   ", "x"]).unwrap();
        assert_eq!(vectors.len(), 3);
        assert!(vectors.iter().all(|v| v.len() == 384));
        assert_eq!(model.embed(&[]).unwrap(), Vec::<Vec<i8>>::new());
        assert_eq!(model.embed_query("").unwrap().len(), 384);
    }
}
