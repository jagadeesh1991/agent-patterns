//! Embeddings with all-MiniLM-L6-v2, on the CPU.

use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, anyhow};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use tokenizers::Tokenizer;
use tract_onnx::prelude::*;

use crate::corpus::MODEL;

pub const DIMENSIONS: usize = 384;
/// Text is padded to one of these lengths, in tokens. Longer text is cut off.
const LENGTHS: [usize; 4] = [32, 64, 128, 256];

pub struct Embedder {
    tokenizer: Tokenizer,
    models: BTreeMap<usize, Arc<TypedRunnableModel>>,
}

impl Embedder {
    pub fn load() -> Result<Self> {
        let path = format!("{MODEL}/tokenizer.json");
        let mut tokenizer = Tokenizer::from_file(path)
            .map_err(|e| anyhow!("{e}"))
            .context("no model: run `retrieval fetch`")?;
        // The file asks for padding and truncation of its own.
        tokenizer.with_padding(None);
        tokenizer
            .with_truncation(None)
            .map_err(|e| anyhow!("{e}"))?;
        let mut models = BTreeMap::new();
        for length in LENGTHS {
            let mut model = tract_onnx::onnx().model_for_path(format!("{MODEL}/model.onnx"))?;
            for input in 0..model.inputs.len() {
                model.set_input_fact(input, i64::fact([1, length]).into())?;
            }
            models.insert(length, model.into_optimized()?.into_runnable()?);
        }
        Ok(Self { tokenizer, models })
    }

    /// Vectors of length 1, so that the dot product is the cosine similarity. Results are kept in
    /// `data/`, by the hash of the texts.
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let hash = Sha256::digest(serde_json::to_vec(texts)?);
        let name: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        let cache = PathBuf::from(format!("data/embeddings-{name}.bin"));
        if let Ok(bytes) = fs::read(&cache)
            && bytes.len() == texts.len() * DIMENSIONS * 4
        {
            let (numbers, _) = bytes.as_chunks::<4>();
            let numbers: Vec<f32> = numbers.iter().map(|b| f32::from_le_bytes(*b)).collect();
            return Ok(numbers.chunks(DIMENSIONS).map(<[f32]>::to_vec).collect());
        }
        let vectors: Vec<Vec<f32>> = texts
            .par_iter()
            .map(|text| self.embed_one(text))
            .collect::<Result<_>>()?;
        let bytes: Vec<u8> = vectors
            .iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        fs::write(cache, bytes)?;
        Ok(vectors)
    }

    fn embed_one(&self, text: &str) -> Result<Vec<f32>> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| anyhow!("{e}"))?;
        let ids = encoding.get_ids();
        let longest = LENGTHS[LENGTHS.len() - 1];
        let used = ids.len().min(longest);
        let length = LENGTHS.into_iter().find(|l| *l >= used).unwrap_or(longest);

        let input = |value: &dyn Fn(usize) -> i64| -> TValue {
            let row = |(_, i): (usize, usize)| if i < used { value(i) } else { 0 };
            Tensor::from(tract_ndarray::Array2::from_shape_fn((1, length), row)).into()
        };
        // In the order of the model: token ids, attention mask, token types.
        let inputs = tvec![input(&|i| ids[i].into()), input(&|_| 1), input(&|_| 0)];
        let output = self.models[&length].run(inputs)?;
        let states = output[0].to_plain_array_view::<f32>()?;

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

    /// Needs `retrieval fetch`.
    #[test]
    #[ignore = "needs the model"]
    fn similar_sentences_are_close() {
        std::env::set_current_dir("../..").unwrap();
        let texts = [
            "A man is eating food.",
            "A man eats something.",
            "The sky is blue.",
        ];
        let texts: Vec<String> = texts.iter().map(|t| (*t).to_owned()).collect();
        let vectors = Embedder::load().unwrap().embed(&texts).unwrap();
        assert_eq!(search(&vectors, &vectors[0]), [0, 1, 2]);
    }
}
