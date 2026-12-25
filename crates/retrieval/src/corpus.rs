//! The code that is searched, and the files that `fetch` downloads.

use std::{collections::BTreeMap, fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

pub const VENDOR: &str = "data/vendor";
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

/// A source file. Lines are numbered from 0.
pub struct File {
    pub path: String,
    pub lines: Vec<String>,
}

impl File {
    /// The line as search systems see it, or `None` if it is hidden or blank.
    ///
    /// Doc comments are hidden, because the questions are made from them.
    pub fn visible(&self, line: usize) -> Option<&str> {
        let text = self.lines[line].as_str();
        let start = text.trim_start();
        let is_doc = start.starts_with("///") || start.starts_with("//!");
        (!start.is_empty() && !is_doc).then_some(text)
    }
}

/// Downloads the code and, if `with_models`, the two models. All are checked against checksums.
pub fn fetch(with_models: bool) -> Result<()> {
    let mut vendor = Command::new("cargo");
    vendor.args(["vendor", "--quiet", "--locked", "--versioned-dirs"]);
    vendor.args(["--manifest-path", "corpus/Cargo.toml", VENDOR]);
    run(vendor.stdout(std::process::Stdio::null()))?;
    if !with_models {
        return Ok(());
    }
    download(MODEL_URL, MODEL_ARCHIVE, MODEL_SHA256)?;
    run(Command::new("tar").args(["xzf", MODEL_ARCHIVE, "-C", "data/model"]))?;
    for (source, name, sha256) in RERANKER_FILES {
        let url = format!("{RERANKER_URL}/{source}");
        download(&url, &format!("{RERANKER}/{name}"), sha256)?;
    }
    Ok(())
}

/// Downloads a file unless it is there, and checks it in both cases.
fn download(url: &str, path: &str, sha256: &str) -> Result<()> {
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

/// The directories of the crates to search: those that `corpus/Cargo.toml` names.
pub fn packages() -> Result<Vec<String>> {
    let manifest = fs::read_to_string("corpus/Cargo.toml")?;
    let packages = manifest.lines().filter_map(|line| {
        let (name, version) = line.split_once(" = \"=")?;
        Some(format!("{name}-{}", version.trim_end_matches('"')))
    });
    Ok(packages.collect())
}

/// Reads all library and program sources. Tests, benchmarks and examples are left out.
pub fn load() -> Result<Vec<File>> {
    let mut files = BTreeMap::new();
    for package in packages()? {
        for dir in ["src", "crates"] {
            collect(&Path::new(VENDOR).join(&package).join(dir), &mut files)?;
        }
    }
    ensure!(!files.is_empty(), "no code found: run `retrieval fetch`");
    let file = |(path, text): (String, String)| File {
        path,
        lines: text.lines().map(str::to_owned).collect(),
    };
    Ok(files.into_iter().map(file).collect())
}

fn collect(dir: &Path, files: &mut BTreeMap<String, String>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|e| e == "rs")
            && !["tests.rs", "testutil.rs"]
                .iter()
                .any(|name| path.ends_with(name))
        {
            let name = path.strip_prefix(VENDOR)?.to_string_lossy().into_owned();
            files.insert(name, fs::read_to_string(&path)?);
        }
    }
    Ok(())
}
