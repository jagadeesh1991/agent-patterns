//! Two small models that run on the CPU: one turns text into a vector, one judges a pair of texts.
//!
//! All paths are relative to the root of the workspace.

use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, anyhow};
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokenizers::{EncodeInput, Tokenizer};
use tract_onnx::prelude::*;

mod download;

use download::{MODEL, RERANKER};
pub use download::{download, fetch_embedder, fetch_reranker, run};

const DIMENSIONS: usize = 384;
/// Text is padded to one of these lengths, in tokens. Longer text is cut off.
const LENGTHS: [usize; 4] = [32, 64, 128, 256];

/// A BERT model with its tokenizer.
struct Model {
    tokenizer: Tokenizer,
    by_length: BTreeMap<usize, Arc<TypedRunnableModel>>,
}

impl Model {
    fn load(directory: &str) -> Result<Self> {
        let mut tokenizer = Tokenizer::from_file(format!("{directory}/tokenizer.json"))
            .map_err(|e| anyhow!("{e}"))
            .context("no model: run the `fetch` command")?;
        // The files ask for padding and truncation of their own.
        tokenizer.with_padding(None);
        tokenizer
            .with_truncation(None)
            .map_err(|e| anyhow!("{e}"))?;
        let mut by_length = BTreeMap::new();
        for length in LENGTHS {
            let mut model = tract_onnx::onnx().model_for_path(format!("{directory}/model.onnx"))?;
            for input in 0..model.inputs.len() {
                model.set_input_fact(input, i64::fact([1, length]).into())?;
            }
            by_length.insert(length, model.into_optimized()?.into_runnable()?);
        }
        Ok(Self {
            tokenizer,
            by_length,
        })
    }

    /// Returns the output of the model, and how many tokens were not padding.
    fn run<'s>(&self, text: impl Into<EncodeInput<'s>>) -> Result<(TValue, usize)> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| anyhow!("{e}"))?;
        let (ids, types) = (encoding.get_ids(), encoding.get_type_ids());
        let longest = LENGTHS[LENGTHS.len() - 1];
        let used = ids.len().min(longest);
        let length = LENGTHS.into_iter().find(|l| *l >= used).unwrap_or(longest);

        let input = |value: &dyn Fn(usize) -> i64| -> TValue {
            let cell = |(_, i): (usize, usize)| if i < used { value(i) } else { 0 };
            Tensor::from(tract_ndarray::Array2::from_shape_fn((1, length), cell)).into()
        };
        // Both models take token ids, attention mask and token types, in this order.
        let inputs = tvec![
            input(&|i| ids[i].into()),
            input(&|_| 1),
            input(&|i| types[i].into())
        ];
        let mut output = self.by_length[&length].run(inputs)?;
        Ok((output.remove(0), used))
    }
}

/// all-MiniLM-L6-v2: similar texts get similar vectors.
pub struct Embedder(Model);

impl Embedder {
    pub fn load() -> Result<Self> {
        Ok(Self(Model::load(MODEL)?))
    }

    /// Vectors of length 1, so that the dot product is the cosine similarity.
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let numbers = cached("embeddings", &texts, texts.len() * DIMENSIONS, || {
            let vectors = texts.par_iter().map(|text| self.embed_one(text));
            Ok(vectors.collect::<Result<Vec<_>>>()?.concat())
        })?;
        Ok(numbers.chunks(DIMENSIONS).map(<[f32]>::to_vec).collect())
    }

    fn embed_one(&self, text: &str) -> Result<Vec<f32>> {
        let (output, used) = self.0.run(text)?;
        let states = output.to_plain_array_view::<f32>()?;
        let mut vector = vec![0.0; DIMENSIONS];
        for token in 0..used {
            for (i, sum) in vector.iter_mut().enumerate() {
                *sum += states[[0, token, i]];
            }
        }
        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        vector.iter_mut().for_each(|x| *x /= norm);
        Ok(vector)
    }
}

/// ms-marco-MiniLM-L6-v2: reads a question and a text together, and says how well they fit. Better
/// than comparing vectors, but too slow for every chunk.
pub struct Reranker(Model);

impl Reranker {
    pub fn load() -> Result<Self> {
        Ok(Self(Model::load(RERANKER)?))
    }

    /// One number per pair. Higher is better.
    pub fn score(&self, pairs: &[(&str, &str)]) -> Result<Vec<f32>> {
        cached("reranked", &pairs, pairs.len(), || {
            let score = |pair: &(&str, &str)| -> Result<f32> {
                let (output, _) = self.0.run(*pair)?;
                Ok(output.to_plain_array_view::<f32>()?[[0, 0]])
            };
            pairs.par_iter().map(score).collect()
        })
    }
}

/// Keeps results in `data/`, by the hash of what they were made from.
fn cached(
    kind: &str,
    source: &impl Serialize,
    count: usize,
    make: impl FnOnce() -> Result<Vec<f32>>,
) -> Result<Vec<f32>> {
    let hash = Sha256::digest(serde_json::to_vec(source)?);
    let name: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    let path = PathBuf::from(format!("data/{kind}-{name}.bin"));
    if let Ok(bytes) = fs::read(&path)
        && bytes.len() == count * 4
    {
        let (numbers, _) = bytes.as_chunks::<4>();
        return Ok(numbers.iter().map(|b| f32::from_le_bytes(*b)).collect());
    }
    let numbers = make()?;
    let bytes: Vec<u8> = numbers.iter().flat_map(|x| x.to_le_bytes()).collect();
    fs::write(path, bytes)?;
    Ok(numbers)
}

/// Indexes of `vectors`, most similar first.
pub fn search(vectors: &[Vec<f32>], query: &[f32]) -> Vec<usize> {
    let score = |v: &Vec<f32>| v.iter().zip(query).map(|(a, b)| a * b).sum::<f32>();
    let mut ranked: Vec<(usize, f32)> = vectors.iter().map(score).enumerate().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().map(|(index, _)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

    /// Needs the models: `retrieval fetch`.
    #[test]
    #[ignore = "needs the model"]
    fn similar_sentences_are_close() {
        std::env::set_current_dir(ROOT).unwrap();
        let texts = [
            "A man is eating food.",
            "A man eats something.",
            "The sky is blue.",
        ];
        let texts: Vec<String> = texts.iter().map(|t| (*t).to_owned()).collect();
        let vectors = Embedder::load().unwrap().embed(&texts).unwrap();
        assert_eq!(search(&vectors, &vectors[0]), [0, 1, 2]);
    }

    /// The expected scores are in the documentation of the model: about 8.6 and -4.3.
    #[test]
    #[ignore = "needs the model"]
    fn the_answer_scores_higher_than_a_text_on_the_topic() {
        std::env::set_current_dir(ROOT).unwrap();
        let question = "How many people live in Berlin?";
        let answer = "Berlin had a population of 3,520,031 registered inhabitants in an area of \
                      891.82 square kilometers.";
        let other = "Berlin is well known for its museums.";
        let pairs = [(question, answer), (question, other)];
        let scores = Reranker::load().unwrap().score(&pairs).unwrap();
        assert!((scores[0] - 8.6).abs() < 0.2, "{scores:?}");
        assert!((scores[1] + 4.3).abs() < 0.2, "{scores:?}");
    }
}
