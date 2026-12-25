//! The code that is searched, and the files that `fetch` downloads.

use std::{collections::BTreeMap, fs, path::Path, process::Command};

use anyhow::{Result, ensure};
use code_index::File;
use local_models::run;

pub const VENDOR: &str = "data/vendor";
/// Downloads the code and, if `with_models`, the two models. All are checked against checksums.
pub fn fetch(with_models: bool) -> Result<()> {
    let mut vendor = Command::new("cargo");
    vendor.args(["vendor", "--quiet", "--locked", "--versioned-dirs"]);
    vendor.args(["--manifest-path", "corpus/Cargo.toml", VENDOR]);
    run(vendor.stdout(std::process::Stdio::null()))?;
    if !with_models {
        return Ok(());
    }
    local_models::fetch_embedder()?;
    local_models::fetch_reranker()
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
    let file = |(path, text): (String, String)| File::new(path, &text);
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
