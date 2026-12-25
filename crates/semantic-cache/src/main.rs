//! Measures wrong hits against answers saved, on pairs of questions that people have labeled.

use std::fs::File;

use anyhow::{Result, bail, ensure};
use local_models::{Embedder, download, fetch_embedder};
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::RowAccessor;
use semantic_cache::{differs, normal};

const USAGE: &str = "usage:
  semantic-cache fetch   download the model and the pairs
  semantic-cache dev     compare thresholds on the development pairs
  semantic-cache test    measure on the test pairs, with three of the thresholds";

/// The lowest threshold in `dev` with at most 5% wrong hits on both sets is 0.98. The others show what a lower
/// one would do.
const THRESHOLDS: [f32; 3] = [0.90, 0.95, 0.98];

struct Set {
    title: &'static str,
    path: &'static str,
    url: &'static str,
    sha256: &'static str,
    /// The column of the first text. The second text and the label follow.
    first: usize,
    /// The rows for development and for test.
    rows: [std::ops::Range<usize>; 2],
}

/// Real questions from Quora, labeled by people. Part of GLUE.
const QUORA: Set = Set {
    title: "Quora questions",
    path: "data/pairs/quora.parquet",
    url: "https://huggingface.co/datasets/nyu-mll/glue/resolve/main/qqp/validation-00000-of-00001.parquet",
    sha256: "efd86a539c412d74874ee451573d7bd142f56c47fe36de033b9f367d8bb0fa71",
    first: 0,
    rows: [0..3_000, 20_000..30_000],
};

/// Sentences with the same words in another order, made to fool models. PAWS, by Google.
const PAWS: Set = Set {
    title: "PAWS sentences",
    path: "data/pairs/paws.parquet",
    url: "https://huggingface.co/datasets/google-research-datasets/paws/resolve/main/labeled_final/test-00000-of-00001.parquet",
    sha256: "ae342ff12bb84b84b95f468abf5db6cb7c7bd578271299fe9c99be75b8132f4d",
    first: 1,
    rows: [0..3_000, 3_000..8_000],
};

struct Pair {
    texts: [String; 2],
    same: bool,
    similarity: f32,
}

fn main() -> Result<()> {
    let command = std::env::args().nth(1);
    let test = match command.as_deref() {
        Some("fetch") => {
            fetch_embedder()?;
            return [QUORA, PAWS]
                .iter()
                .try_for_each(|set| download(set.url, set.path, set.sha256));
        }
        Some("dev") => false,
        Some("test") => true,
        _ => bail!(USAGE),
    };
    let embedder = Embedder::load()?;
    println!(
        "Reused: share of pairs with the same meaning that hit. Wrong: share of the hits that were wrong."
    );
    println!("Fooled: share of pairs with another meaning that hit.");
    for set in [QUORA, PAWS] {
        let pairs = load(&set, test, &embedder)?;
        let same = pairs.iter().filter(|pair| pair.same).count();
        println!(
            "\n{}: {} pairs, {same} with the same meaning",
            set.title,
            pairs.len()
        );
        println!(
            "  {:<24}{:>9}{:>7}{:>9}{:>15}{:>9}",
            "", "reused", "hits", "wrong", "95% range", "fooled"
        );
        show("Same words", &pairs, |pair| {
            normal(&pair.texts[0]) == normal(&pair.texts[1])
        });
        let thresholds = if test {
            THRESHOLDS.to_vec()
        } else {
            vec![0.80, 0.85, 0.90, 0.92, 0.94, 0.95, 0.96, 0.97, 0.98]
        };
        for threshold in thresholds {
            let similar = |pair: &Pair| pair.similarity >= threshold;
            show(&format!("Similarity {threshold:.2}"), &pairs, similar);
            let safe =
                |pair: &Pair| similar(pair) && differs(&pair.texts[0], &pair.texts[1]).is_none();
            show("  and no difference", &pairs, safe);
        }
    }
    Ok(())
}

fn show(name: &str, pairs: &[Pair], hit: impl Fn(&Pair) -> bool) {
    let count = |same: bool| {
        let of_kind = pairs.iter().filter(|pair| pair.same == same);
        let hits = of_kind.clone().filter(|pair| hit(pair)).count() as f64;
        (hits, of_kind.count() as f64)
    };
    let ((right, same), (wrong, other)) = (count(true), count(false));
    let share = |part: f64, all: f64| {
        if all == 0.0 {
            "-".into()
        } else {
            format!("{:.1}%", 100.0 * part / all)
        }
    };
    let hits = right + wrong;
    println!(
        "  {name:<24}{:>9}{:>7}{:>9}{:>15}{:>9}",
        share(right, same),
        hits,
        share(wrong, hits),
        range(wrong, hits),
        share(wrong, other)
    );
}

/// The 95% interval of a share, by Wilson's formula. It also works for small numbers.
fn range(part: f64, all: f64) -> String {
    if all == 0.0 {
        return "-".into();
    }
    let z = 1.96_f64;
    let (share, spread) = (part / all, z * z / all);
    let middle = (share + spread / 2.0) / (1.0 + spread);
    let half = z * (share * (1.0 - share) / all + spread / (4.0 * all)).sqrt() / (1.0 + spread);
    format!(
        "{:.1}-{:.1}%",
        100.0 * (middle - half).max(0.0),
        100.0 * (middle + half)
    )
}

fn load(set: &Set, test: bool, embedder: &Embedder) -> Result<Vec<Pair>> {
    let reader = SerializedFileReader::new(File::open(set.path)?)?;
    let mut texts = Vec::new();
    let mut labels = Vec::new();
    let rows = &set.rows[usize::from(test)];
    for row in reader.get_row_iter(None)?.skip(rows.start).take(rows.len()) {
        let row = row?;
        texts.push(row.get_string(set.first)?.clone());
        texts.push(row.get_string(set.first + 1)?.clone());
        labels.push(row.get_long(set.first + 2)? == 1);
    }
    ensure!(!labels.is_empty(), "no pairs in {}", set.path);
    let vectors = embedder.embed(&texts)?;
    let pairs = labels.into_iter().enumerate().map(|(i, same)| Pair {
        similarity: vectors[2 * i]
            .iter()
            .zip(&vectors[2 * i + 1])
            .map(|(a, b)| a * b)
            .sum(),
        texts: [texts[2 * i].clone(), texts[2 * i + 1].clone()],
        same,
    });
    Ok(pairs.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_agrees_with_published_values() {
        assert_eq!(range(0.0, 10.0), "0.0-27.8%");
        assert_eq!(range(5.0, 10.0), "23.7-76.3%");
    }
}
