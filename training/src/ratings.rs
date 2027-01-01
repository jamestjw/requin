//! Strength estimates against reference engines. Results never reach training or promotion.

use std::{fs, path::Path};

use rand::{SeedableRng, rngs::StdRng};
use serde::Deserialize;
use serde_json::json;

use crate::{
    Result,
    matches::{self, Report},
    play,
    series::digest,
};

pub const CLOCK: &str = "2+0.02";
const REFERENCES: &str = include_str!("../references.json");

/// An engine and its CCRL Blitz rating from the list of 25 December 2026.
#[derive(Deserialize)]
struct Reference {
    name: String,
    elo: f64,
    file: String,
}

/// A paired score with a normal-approximation 95% interval, as Elo differences.
pub struct Margin {
    pub score: f64,
    pub elo: [f64; 3],
}

impl Margin {
    pub fn of(report: &Report) -> Self {
        let pairs = report.penta.iter().sum::<usize>() as f64;
        let moment = |centre: f64, power: i32| {
            let sum: f64 = (0u8..)
                .zip(&report.penta)
                .map(|(i, &n)| n as f64 * (f64::from(i) / 4.0 - centre).powi(power))
                .sum();
            sum / pairs
        };
        let score = moment(0.0, 1);
        let error = 1.96 * (moment(score, 2) / pairs).sqrt();
        Margin {
            score,
            elo: [score - error, score, score + error].map(elo),
        }
    }
}

fn elo(score: f64) -> f64 {
    let score = score.clamp(0.0, 1.0);
    400.0 * (score / (1.0 - score)).log10()
}

pub fn run(
    network: &Path,
    out: &Path,
    fast: &Path,
    binaries: &Path,
    [pairs, concurrency]: [usize; 2],
    seed: u64,
    names: &[String],
) -> Result<()> {
    let known: Vec<Reference> = serde_json::from_str(REFERENCES)?;
    let chosen = names
        .iter()
        .map(|name| {
            known
                .iter()
                .find(|reference| reference.name == *name)
                .ok_or_else(|| format!("{name} is not in references.json"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    fs::create_dir_all(out)?;
    for reference in chosen {
        let dir = out.join(&reference.file);
        fs::create_dir(&dir)?;
        let book = dir.join("openings.epd");
        play::openings(&book, pairs, &mut StdRng::seed_from_u64(seed))?;
        let binary = binaries.join(&reference.file);
        let report = matches::benchmark(
            &dir,
            fast,
            network,
            &binary,
            &reference.name,
            pairs,
            concurrency,
        )?;
        let margin = Margin::of(&report);
        let [low, rating, high] = margin.elo.map(|gap| reference.elo + gap);
        let summary = json!({
            "network": digest(network)?, "reference": reference.name, "reference_elo": reference.elo,
            "reference_binary": digest(&binary)?, "clock": CLOCK, "pairs": pairs, "seed": seed,
            "match": report, "score": margin.score, "rating": rating, "low": low, "high": high,
            "engine": digest(&std::env::current_exe()?)?, "fastchess": digest(fast)?,
        });
        fs::write(
            dir.join("summary.json"),
            serde_json::to_vec_pretty(&summary)?,
        )?;
        println!(
            "{} ({}): {:.1}% of {} games, rating {rating:.0} [{low:.0}, {high:.0}]",
            reference.name,
            reference.elo,
            100.0 * margin.score,
            2 * pairs
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matches::Verdict;

    #[test]
    fn margins_use_pair_scores_and_handle_sweeps() {
        let report = |penta| Report {
            wins: 0,
            draws: 0,
            losses: 0,
            penta,
            verdict: Verdict::Fixed,
        };
        let even = Margin::of(&report([0, 0, 50, 0, 0]));
        assert_eq!(even.elo, [0.0; 3]);
        let ahead = Margin::of(&report([29, 32, 147, 57, 74]));
        assert!((ahead.score - 0.5848).abs() < 1e-4);
        assert!((ahead.elo[1] - 59.5).abs() < 0.1);
        assert!((ahead.elo[2] - ahead.elo[0] - 44.5).abs() < 1.0);
        assert_eq!(Margin::of(&report([0, 0, 0, 0, 9])).elo, [f64::INFINITY; 3]);
    }

    #[test]
    fn listed_references_have_unique_names_and_files() {
        let known: Vec<Reference> = serde_json::from_str(REFERENCES).unwrap();
        for (i, a) in known.iter().enumerate() {
            assert!(
                known[..i]
                    .iter()
                    .all(|b| a.name != b.name && a.file != b.file)
            );
        }
    }
}
