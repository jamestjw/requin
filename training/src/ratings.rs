use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

use rand::{SeedableRng, rngs::StdRng};
use serde_json::json;

use crate::{
    Result,
    matches::{self, Verdict},
    play,
    series::{Attempt, digest},
};

pub const CLOCK: &str = "2+0.02";
const PAIRS: usize = 128;
const SEED: u64 = 2027010101;
const ANCHOR: f64 = 2016.0;

fn estimate(score: f64) -> Option<f64> {
    (score > 0.0 && score < 1.0).then(|| ANCHOR + 400.0 * (score / (1.0 - score)).log10())
}

pub fn run(out: &Path, fast: &Path, reference: &Path, runs: &[String]) -> Result<()> {
    let manifest = out.join("protocol.json");
    if out.try_exists()? && !manifest.try_exists()? && fs::read_dir(out)?.next().is_some() {
        return Err("use a separate empty directory for ratings".into());
    }
    fs::create_dir_all(out)?;
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(out.join("ratings.lock"))?;
    lock.try_lock()?;
    let mut promoted = BTreeMap::new();
    for root in runs {
        let root = Path::new(root);
        for row in fs::read_to_string(root.join("history.tsv"))?
            .lines()
            .skip(1)
        {
            let fields: Vec<_> = row.split('\t').collect();
            if fields.len() < 11 {
                return Err("invalid history row".into());
            }
            if fields[2] != "Promote" {
                continue;
            }
            let id = fields[0].parse::<usize>()?;
            let generation = fields[1].parse::<usize>()?;
            let dir = root.join(format!("attempt-{id:05}"));
            let attempt: Attempt = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
            let net = dir.join("candidate.nnue");
            if attempt.gate.verdict != Verdict::Promote
                || attempt.id != id
                || fields[10] != attempt.candidate
                || digest(&net)? != attempt.candidate
                || promoted
                    .insert(generation, (net, attempt.candidate))
                    .is_some()
            {
                return Err(format!("invalid or duplicate generation {generation}").into());
            }
        }
    }
    let book = out.join("openings.epd");
    if !manifest.try_exists()? {
        play::openings(&book, PAIRS, &mut StdRng::seed_from_u64(SEED))?;
    }
    let protocol = json!({
        "reference": "Blunder 5.0.0", "ccrl_blitz_2026_12_25": ANCHOR,
        "clock": CLOCK, "pairs": PAIRS, "seed": SEED,
        "book": digest(&book)?, "reference_binary": digest(reference)?,
        "fastchess": digest(fast)?, "engine": digest(&std::env::current_exe()?)?
    });
    let encoded = serde_json::to_vec_pretty(&protocol)?;
    if manifest.try_exists()? {
        if fs::read(&manifest)? != encoded {
            return Err("rating protocol changed; use a new output directory".into());
        }
    } else {
        fs::write(&manifest, encoded)?;
    }
    let mut scores = BTreeMap::new();
    let mut pending = Vec::new();
    for (generation, (net, hash)) in promoted.into_iter().rev() {
        let dest = out.join(format!("g{generation}"));
        if dest.try_exists()? {
            if fs::read(dest.join("openings.epd"))? != fs::read(&book)? {
                return Err("rating book changed".into());
            }
            scores.insert(
                generation,
                matches::benchmark_evidence(&dest, PAIRS, &hash)?,
            );
        } else {
            pending.push((generation, net, dest));
        }
    }
    publish(out, &scores)?;
    for (generation, net, dest) in pending {
        let work = out.join(format!("pending-g{generation}-{}", std::process::id()));
        fs::create_dir(&work)?;
        fs::copy(&book, work.join("openings.epd"))?;
        println!("Benchmarking generation {generation}: {}", net.display());
        let result = matches::benchmark(&work, fast, &net, reference, PAIRS)?;
        fs::rename(work, dest)?;
        scores.insert(generation, result);
        publish(out, &scores)?;
    }
    Ok(())
}

fn publish(out: &Path, scores: &BTreeMap<usize, matches::Report>) -> Result<()> {
    let mut text =
        String::from("generation\twins\tdraws\tlosses\tscore_pct\tblitz_proxy\tpaired_se_pct\n");
    for (generation, r) in scores {
        let p = (r.wins as f64 + 0.5 * r.draws as f64) / (2 * PAIRS) as f64;
        let sum: f64 = r
            .penta
            .iter()
            .enumerate()
            .map(|(i, &n)| n as f64 * (i as f64 / 4.0 - p).powi(2))
            .sum();
        let se = (sum / (PAIRS * (PAIRS - 1)) as f64).sqrt();
        let rating = estimate(p).map_or_else(|| "saturated".to_string(), |v| format!("{v:.0}"));
        writeln!(
            text,
            "{generation}\t{}\t{}\t{}\t{:.2}\t{rating}\t{:.2}",
            r.wins,
            r.draws,
            r.losses,
            100.0 * p,
            100.0 * se
        )?;
    }
    fs::write(out.join("trajectory.tmp"), text)?;
    fs::rename(out.join("trajectory.tmp"), out.join("trajectory.tsv"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_is_relative_to_the_reference_and_handles_sweeps() {
        assert_eq!(estimate(0.5), Some(ANCHOR));
        assert_eq!(estimate(0.0), None);
        assert_eq!(estimate(1.0), None);
        assert!((estimate(0.75).unwrap() - 2206.85).abs() < 0.01);
    }
}
