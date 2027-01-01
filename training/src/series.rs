use std::collections::HashSet;
use std::fmt::Write;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use blake2::{Blake2b, Digest, digest::consts::U32};
use rand::{Rng, SeedableRng, rngs::StdRng};
use requin::nnue::Network;
use serde::{Deserialize, Serialize};

use crate::{
    Result,
    matches::{Report, Verdict},
    play, zero,
};

/// Where a series continues from, and a fixed training recipe for every attempt.
#[derive(Serialize, Deserialize, Clone)]
pub struct Recipe {
    pub initial: String,
    pub generation: usize,
    pub workers: usize,
    pub concurrency: usize,
    pub rate: f32,
    pub outcome_weight: f32,
    pub extreme_keep: f64,
    /// Earlier shards mixed into each attempt, including those from replaced champions.
    pub replay: usize,
}

impl Recipe {
    fn is_valid(&self) -> bool {
        (1..=8).contains(&self.workers)
            && (1..=8).contains(&self.concurrency)
            && self.rate > 0.0
            && (0.0..=1.0).contains(&self.outcome_weight)
            && (0.0..=1.0).contains(&self.extreme_keep)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Config {
    pub games: usize,
    #[serde(default)]
    pub move_ms: i64,
    #[serde(default)]
    pub clock: String,
    #[serde(default)]
    pub from_gen8: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<Recipe>,
    pub epochs: usize,
    pub pairs: usize,
    pub seed: u64,
}

impl Config {
    pub fn attempt_offset(&self) -> usize {
        if self.from_gen8 { 11 } else { 0 }
    }

    fn initial(&self, path: &Path) -> Result<String> {
        let expected = if let Some(recipe) = &self.recipe {
            recipe.initial.clone()
        } else if self.from_gen8 {
            "ab0b1dc41c6d9774301d1df71241aa0cd0679a74a1897e63ec0b026a73dd4091".to_owned()
        } else {
            Network::decode(&zero())?.fingerprint().to_owned()
        };
        if digest(path)? != expected {
            return Err("unexpected initial network".into());
        }
        Ok(expected)
    }

    pub fn continues(&self) -> bool {
        self.from_gen8 || self.recipe.is_some()
    }

    pub fn first_generation(&self) -> usize {
        match &self.recipe {
            Some(recipe) => recipe.generation,
            None if self.from_gen8 => 8,
            None => 0,
        }
    }

    pub fn concurrency(&self) -> usize {
        self.recipe.as_ref().map_or(1, |recipe| recipe.concurrency)
    }

    pub fn baseline_pairs(&self) -> usize {
        self.pairs.min(if self.recipe.is_some() { 128 } else { 64 })
    }
}

#[derive(Serialize, Deserialize)]
struct Run {
    config: Config,
    executable: String,
    fastchess: String,
    baseline: String,
}

#[derive(Serialize, Deserialize)]
pub struct Attempt {
    pub id: usize,
    #[serde(default)]
    pub outcome_weight: f32,
    #[serde(default)]
    pub move_ms: i64,
    #[serde(default)]
    pub epochs: usize,
    pub actor: String,
    pub candidate: String,
    pub results: [usize; 4],
    pub fresh: usize,
    pub positions: usize,
    pub shard: String,
    pub gate: Report,
    pub baseline: Option<Report>,
}

pub struct Series {
    pub root: PathBuf,
    pub fast: PathBuf,
    pub config: Config,
    pub history: Vec<Attempt>,
    used: HashSet<String>,
    _lock: File,
}

pub fn digest(path: &Path) -> Result<String> {
    let mut hash = Blake2b::<U32>::new();
    std::io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

impl Series {
    pub fn open(root: &str, fast: &str, config: Option<(Config, Option<&Path>)>) -> Result<Self> {
        let fast = fs::canonicalize(fast)?;
        let executable = digest(&std::env::current_exe()?)?;
        let fastchess = digest(&fast)?;
        if let Some((cfg, source)) = &config {
            if cfg.games == 0
                || cfg.epochs == 0
                || cfg.pairs == 0
                || !(1..=60000).contains(&cfg.move_ms)
                || cfg.epochs > usize::MAX - 2
                || cfg.continues() != source.is_some()
                || cfg.recipe.as_ref().is_some_and(|r| !r.is_valid())
            {
                return Err(crate::USAGE.into());
            }
            if let Some(path) = source {
                cfg.initial(path)?;
            }
            fs::create_dir(root)?;
        }
        let root = fs::canonicalize(root)?;
        let lock = File::options()
            .create(true)
            .append(true)
            .open(root.join("lock"))?;
        lock.try_lock()?;
        let book = root.join("baseline.epd");
        let base = root.join("initial.nnue");
        let manifest = root.join("run.json");
        let run = if let Some((config, source)) = config {
            if let Some(path) = source {
                fs::copy(path, &base)?;
            } else {
                fs::write(&base, zero())?;
            }
            play::openings(
                &book,
                config.baseline_pairs(),
                &mut StdRng::seed_from_u64(config.seed),
            )?;
            let run = Run {
                config,
                executable,
                fastchess,
                baseline: digest(&book)?,
            };
            fs::write(manifest, serde_json::to_vec_pretty(&run)?)?;
            run
        } else {
            let run: Run = serde_json::from_slice(&fs::read(manifest)?)?;
            if run.executable != executable
                || run.fastchess != fastchess
                || run.baseline != digest(&book)?
                || run.config.clock != crate::matches::CLOCK
            {
                return Err("run binaries, clock or baseline openings changed".into());
            }
            run
        };
        let mut series = Series {
            root,
            fast,
            config: run.config,
            history: vec![],
            used: fs::read_to_string(book)?
                .lines()
                .map(str::to_owned)
                .collect(),
            _lock: lock,
        };
        let initial = series.config.initial(&base)?;
        let mut actor = initial.clone();
        let attempts = fs::read_dir(&series.root)?
            .collect::<std::io::Result<Vec<_>>>()?
            .iter()
            .filter(|e| e.file_name().to_string_lossy().starts_with("attempt-"))
            .count();
        for n in 1..=attempts {
            let dir = series.path(n);
            let a: Attempt = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
            let candidate = Network::decode(&fs::read(dir.join("candidate.nnue"))?)?;
            if n != a.id
                || a.actor != actor
                || a.candidate != candidate.fingerprint()
                || a.shard != digest(&dir.join("fresh.bin"))?
                || (a.gate.verdict == Verdict::Promote) != a.baseline.is_some()
                || a.gate
                    != crate::matches::evidence(
                        &dir,
                        series.config.pairs,
                        true,
                        &a.candidate,
                        &actor,
                    )?
            {
                return Err(format!("attempt {n} failed its provenance check").into());
            }
            if let Some(report) = &a.baseline {
                let check = dir.join("baseline");
                if run.baseline != digest(&check.join("openings.epd"))?
                    || *report
                        != crate::matches::evidence(
                            &check,
                            series.config.baseline_pairs(),
                            false,
                            &a.candidate,
                            &initial,
                        )?
                {
                    return Err(format!("attempt {n} has inconsistent baseline results").into());
                }
                actor.clone_from(&a.candidate);
            }
            for line in fs::read_to_string(dir.join("openings.epd"))?.lines() {
                if !series.used.insert(line.to_owned()) {
                    return Err(format!("attempt {n} reused an opening").into());
                }
            }
            series.history.push(a);
        }
        series.publish()?;
        Ok(series)
    }

    pub fn path(&self, id: usize) -> PathBuf {
        self.root.join(format!("attempt-{id:05}"))
    }

    pub fn champion(&self) -> PathBuf {
        self.history
            .iter()
            .rev()
            .find(|a| a.gate.verdict == Verdict::Promote)
            .map_or_else(
                || self.root.join("initial.nnue"),
                |a| self.path(a.id).join("candidate.nnue"),
            )
    }

    pub fn generation(&self) -> usize {
        self.history
            .iter()
            .filter(|a| a.gate.verdict == Verdict::Promote)
            .count()
    }

    pub fn begin(&self) -> Result<PathBuf> {
        let dir = self.root.join("pending");
        if dir.try_exists()? {
            let ts = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos();
            fs::rename(&dir, self.root.join(format!("interrupted-{ts}")))?;
        }
        fs::create_dir(&dir)?;
        Ok(dir)
    }

    pub fn book(&self, dir: &Path, rng: &mut StdRng) -> Result<Vec<String>> {
        let path = dir.join("openings.epd");
        for _ in 0..32 {
            let probes = play::openings(&path, self.config.pairs, rng)?;
            if fs::read_to_string(&path)?
                .lines()
                .all(|line| !self.used.contains(line))
            {
                return Ok(probes);
            }
        }
        Err("could not generate a fresh match book".into())
    }

    pub fn commit(&mut self, dir: &Path, attempt: Attempt) -> Result<()> {
        self.used.extend(
            fs::read_to_string(dir.join("openings.epd"))?
                .lines()
                .map(str::to_owned),
        );
        fs::write(
            dir.join("result.json"),
            serde_json::to_vec_pretty(&attempt)?,
        )?;
        fs::rename(dir, self.path(attempt.id))?;
        self.history.push(attempt);
        self.publish()
    }

    fn publish(&self) -> Result<()> {
        let mut table = String::from(
            "attempt\tgeneration\tdecision\tfresh\ttrained\twins\tdraws\tlosses\tscore_pct\tvs_initial_pct\tchampion\tmove_ms\tepochs\n",
        );
        let mut generation = self.config.first_generation();
        let mut hash = self.config.initial(&self.root.join("initial.nnue"))?;
        for a in &self.history {
            if a.gate.verdict == Verdict::Promote {
                generation += 1;
                hash.clone_from(&a.candidate);
            }
            let m = &a.gate;
            let baseline = a
                .baseline
                .as_ref()
                .map(|r| format!("{:.2}", score(r)))
                .unwrap_or_default();
            writeln!(
                table,
                "{}\t{generation}\t{:?}\t{}\t{}\t{}\t{}\t{}\t{:.2}\t{baseline}\t{hash}\t{}\t{}",
                a.id,
                m.verdict,
                a.fresh,
                a.positions,
                m.wins,
                m.draws,
                m.losses,
                score(m),
                a.move_ms,
                a.epochs
            )?;
        }
        fs::write(self.root.join("history.tmp"), table)?;
        fs::rename(self.root.join("history.tmp"), self.root.join("history.tsv"))?;
        fs::copy(self.champion(), self.root.join("champion.tmp"))?;
        fs::rename(
            self.root.join("champion.tmp"),
            self.root.join("champion.nnue"),
        )?;
        Ok(())
    }
}

pub fn score(m: &Report) -> f64 {
    100.0 * (m.wins as f64 + 0.5 * m.draws as f64) / (m.wins + m.draws + m.losses) as f64
}

pub fn compare(
    attempts: [&str; 2],
    out: &Path,
    fast: &Path,
    pairs: usize,
    seed: u64,
) -> Result<()> {
    if pairs == 0 {
        return Err(crate::USAGE.into());
    }
    let [a, b] = attempts.map(Path::new);
    let networks = [a, b].map(|d| d.join("candidate.nnue"));
    let training = [digest(&a.join("train.bin"))?, digest(&b.join("train.bin"))?];
    let fingerprints = [digest(&networks[0])?, digest(&networks[1])?];
    let runner = digest(fast)?;
    fs::create_dir(out)?;
    let book = out.join("openings.epd");
    play::openings(&book, pairs, &mut StdRng::seed_from_u64(seed))?;
    let text = fs::read_to_string(&book)?;
    let held: HashSet<_> = text.lines().collect();
    for (dir, fingerprint) in [a, b].into_iter().zip(&fingerprints) {
        let attempt: Attempt = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
        if fingerprint != &attempt.candidate {
            return Err("candidate fingerprint changed".into());
        }
        let root = dir
            .canonicalize()?
            .parent()
            .ok_or("no run directory")?
            .to_owned();
        let run: Run = serde_json::from_slice(&fs::read(root.join("run.json"))?)?;
        if runner != run.fastchess {
            return Err("fastchess changed".into());
        }
        for n in 0..=attempt.id {
            let path = if n == 0 {
                root.join("baseline.epd")
            } else {
                root.join(format!("attempt-{n:05}/openings.epd"))
            };
            if fs::read_to_string(path)?
                .lines()
                .any(|line| held.contains(line))
            {
                return Err("comparison openings overlap a prior match".into());
            }
        }
    }
    let report = crate::matches::run(out, fast, &networks[0], &networks[1], pairs, None, 1)?;
    let summary = serde_json::json!({
        "attempts": attempts, "clock": crate::matches::CLOCK, "pairs": pairs, "seed": seed,
        "first_score_pct": score(&report), "match": report,
        "same_data": training[0] == training[1], "training": training,
        "networks": fingerprints, "fastchess": runner, "openings": digest(&book)?,
        "executable": digest(&std::env::current_exe()?)?,
    });
    fs::write(
        out.join("comparison.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!("{summary}");
    Ok(())
}

pub fn filter_test(
    root: &Path,
    n: usize,
    out: &Path,
    fast: &Path,
    pairs: usize,
    seed: u64,
) -> Result<()> {
    use bullet_lib::game::formats::bulletformat::ChessBoard;
    let run: Run = serde_json::from_slice(&fs::read(root.join("run.json"))?)?;
    if pairs < 256 || n == 0 || run.fastchess != digest(fast)? {
        return Err(crate::USAGE.into());
    }
    let dir = root.join(format!("attempt-{n:05}"));
    let a: Attempt = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
    if a.id != n || a.epochs == 0 || a.actor == Network::decode(&zero())?.fingerprint() {
        return Err("expected a timed, warm-started attempt".into());
    }
    let mut actor = root.join("initial.nnue");
    let mut used = HashSet::new();
    for book in std::iter::once(root.join("baseline.epd"))
        .chain((1..=n).map(|i| root.join(format!("attempt-{i:05}/openings.epd"))))
    {
        used.extend(fs::read_to_string(book)?.lines().map(str::to_owned));
    }
    for i in (1..n).rev() {
        let prior = root.join(format!("attempt-{i:05}"));
        let result: Attempt = serde_json::from_slice(&fs::read(prior.join("result.json"))?)?;
        if result.gate.verdict == Verdict::Promote {
            actor = prior.join("candidate.nnue");
            break;
        }
    }
    let parent = fs::read(actor)?;
    if parent.len() != zero().len() || Network::decode(&parent)?.fingerprint() != a.actor {
        return Err("actor or trainer width mismatch".into());
    }
    let data = fs::read(dir.join("train.bin"))?;
    let (rows, []) = data.as_chunks::<{ size_of::<ChessBoard>() }>() else {
        return Err("partial training record".into());
    };
    if rows.len() != a.positions || rows.is_empty() {
        return Err("unexpected training set size".into());
    }
    fs::create_dir(out)?;
    let out = out.canonicalize()?;
    let book = out.join("openings.epd");
    let probes = play::openings(&book, pairs, &mut StdRng::seed_from_u64(seed))?;
    if fs::read_to_string(book)?.lines().any(|s| used.contains(s)) {
        return Err("overlapping openings; choose a different seed".into());
    }
    let train = |name: &str, bytes: &[u8]| -> Result<_> {
        let path = out.join(name);
        fs::create_dir(&path)?;
        fs::write(path.join("train.bin"), bytes)?;
        let (weights, net) = crate::fit::train(
            &path,
            bytes.len() / size_of::<ChessBoard>(),
            a.epochs,
            seed,
            Some(&parent),
            a.outcome_weight,
            crate::fit::default_rate(true),
            &probes,
        )?;
        let file = path.join("candidate.nnue");
        fs::write(&file, weights)?;
        Ok((file, net.fingerprint().to_owned()))
    };
    let (control, original) = train("control", &data)?;
    if original != a.candidate {
        return Err("control failed to reproduce the recorded candidate".into());
    }
    let mut rng = StdRng::seed_from_u64(seed);
    let mut kept = Vec::with_capacity(data.len());
    let offset = std::mem::offset_of!(ChessBoard, score);
    for row in rows {
        let cp = i16::from_ne_bytes([row[offset], row[offset + 1]]);
        if cp.unsigned_abs() < 1000 || rng.random_ratio(3, 10) {
            kept.extend_from_slice(row);
        }
    }
    if kept.is_empty() || kept.len() == data.len() {
        return Err("filter produced no comparison".into());
    }
    let (filtered, hash) = train("filtered", &kept)?;
    let report = crate::matches::run(&out, fast, &filtered, &control, pairs, None, 1)?;
    let summary = serde_json::json!({
        "attempt":n, "actor":a.actor, "control":original, "filtered":hash,
        "before":rows.len(), "after":kept.len()/size_of::<ChessBoard>(),
        "seed":seed,"clock":crate::matches::CLOCK,"pairs":pairs,
        "filtered_score_pct":score(&report),"match":report,
    });
    fs::write(
        out.join("comparison.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!("{summary}");
    Ok(())
}

pub fn verify(root: &str, fast: &str, pairs: usize, seed: u64) -> Result<()> {
    if pairs == 0 {
        return Err(crate::USAGE.into());
    }
    let root = fs::canonicalize(root)?;
    let run: Run = serde_json::from_slice(&fs::read(root.join("run.json"))?)?;
    if digest(Path::new(fast))? != run.fastchess {
        return Err("fastchess changed".into());
    }
    let out = root.join(format!("verify-{}-{pairs}-{seed}", crate::matches::CLOCK));
    fs::create_dir_all(&out)?;
    let lock = File::options()
        .append(true)
        .create(true)
        .open(out.join("lock"))?;
    lock.try_lock()?;
    let book = out.join("openings.epd");
    play::openings(&book, pairs, &mut StdRng::seed_from_u64(seed))?;
    let text = fs::read_to_string(&book)?;
    let held: HashSet<_> = text.lines().collect();
    let mut parent = root.join("initial.nnue");
    run.config.initial(&parent)?;
    let mut summary = String::from("generation\tattempt\twins\tdraws\tlosses\tscore_pct\n");
    let mut generation = run.config.first_generation();
    let mut books = vec![root.join("baseline.epd")];
    let mut promoted = vec![];
    for n in 1.. {
        let dir = root.join(format!("attempt-{n:05}"));
        if !dir.try_exists()? {
            break;
        }
        books.push(dir.join("openings.epd"));
        let a: Attempt = serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
        if a.gate.verdict == Verdict::Promote {
            promoted.push((dir, a));
        }
    }
    for path in books {
        if fs::read_to_string(path)?.lines().any(|s| held.contains(s)) {
            return Err(
                "verification openings overlap an earlier match. Use a different seed".into(),
            );
        }
    }
    let exe = digest(&std::env::current_exe()?)?;
    for (dir, a) in promoted {
        let candidate = dir.join("candidate.nnue");
        if digest(&candidate)? != a.candidate
            || digest(&parent)? != a.actor
            || crate::matches::evidence(&dir, run.config.pairs, true, &a.candidate, &a.actor)?
                != a.gate
        {
            return Err("inconsistent champion history".into());
        }
        generation += 1;
        let dest = out.join(format!("g{generation}"));
        let report = if dest.try_exists()? {
            if fs::read_to_string(dest.join("executable"))? != exe
                || fs::read_to_string(dest.join("openings.epd"))? != text
            {
                return Err("verification executable or openings changed".into());
            }
            crate::matches::evidence(&dest, pairs, false, &a.candidate, &a.actor)?
        } else {
            let pending = out.join(format!("pending-{}", std::process::id()));
            fs::create_dir(&pending)?;
            fs::write(pending.join("executable"), &exe)?;
            fs::copy(&book, pending.join("openings.epd"))?;
            let report = crate::matches::run(
                &pending,
                Path::new(fast),
                &candidate,
                &parent,
                pairs,
                None,
                1,
            )?;
            fs::rename(pending, dest)?;
            report
        };
        writeln!(
            summary,
            "{generation}\t{}\t{}\t{}\t{}\t{:.2}",
            a.id,
            report.wins,
            report.draws,
            report.losses,
            score(&report)
        )?;
        fs::write(out.join("scores.tsv"), &summary)?;
        parent = candidate;
    }
    print!("{summary}");
    Ok(())
}
