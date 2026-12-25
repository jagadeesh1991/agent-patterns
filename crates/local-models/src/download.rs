//! Downloads, each checked against a checksum.

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

pub const MODEL: &str = "data/model/onnx";
const MODEL_ARCHIVE: &str = "data/model/minilm.tgz";
/// all-MiniLM-L6-v2 (Apache-2.0), as published by Chroma.
const MODEL_URL: &str = "https://chroma-onnx-models.s3.amazonaws.com/all-MiniLM-L6-v2/onnx.tar.gz";
const MODEL_SHA256: &str = "913d7300ceae3b2dbc2c50d1de4baacab4be7b9380491c27fab7418616a16ec3";

pub const RERANKER: &str = "data/reranker";
/// ms-marco-MiniLM-L6-v2 (Apache-2.0), at a fixed version, with the checksum of each file.
const RERANKER_URL: &str = "https://huggingface.co/cross-encoder/ms-marco-MiniLM-L6-v2/resolve/\
                            233902d25c440f23af6f7d6e94d2946bac0bee0a";
const RERANKER_FILES: [(&str, &str, &str); 2] = [
    (
        "onnx/model.onnx",
        "model.onnx",
        "5d3e70fd0c9ff14b9b5169a51e957b7a9c74897afd0a35ce4bd318150c1d4d4a",
    ),
    (
        "tokenizer.json",
        "tokenizer.json",
        "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
    ),
];

pub fn fetch_embedder() -> Result<()> {
    download(MODEL_URL, MODEL_ARCHIVE, MODEL_SHA256)?;
    run(Command::new("tar").args(["xzf", MODEL_ARCHIVE, "-C", "data/model"]))
}

pub fn fetch_reranker() -> Result<()> {
    for (source, name, sha256) in RERANKER_FILES {
        let url = format!("{RERANKER_URL}/{source}");
        download(&url, &format!("{RERANKER}/{name}"), sha256)?;
    }
    Ok(())
}

/// Downloads a file unless it is there, and checks it in both cases.
pub fn download(url: &str, path: &str, sha256: &str) -> Result<()> {
    if !Path::new(path).exists() {
        fs::create_dir_all(Path::new(path).parent().context("no directory")?)?;
        run(Command::new("curl").args(["-fsSL", "-o", path, url]))?;
    }
    let digest = Sha256::digest(fs::read(path)?);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    ensure!(
        digest == sha256,
        "{path} has the wrong checksum, {digest}: delete it and try again"
    );
    Ok(())
}

pub fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("can't start {command:?}"))?;
    ensure!(status.success(), "{command:?} failed: {status}");
    Ok(())
}
