use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use shakmaty::{CastlingMode, Chess, EnPassantMode, fen::Epd};

use crate::Result;

const CANDIDATE: &str = "Candidate";
const CHAMPION: &str = "Champion";
const PGN: &str = "games.pgn";
const LOG: &str = "fastchess.log";
const EVENTS: &str = "events.ndjson";
pub const CLOCK: &str = "1+0.01";

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub penta: [usize; 5],
    pub verdict: Verdict,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub enum Verdict {
    Promote,
    Reject,
    Inconclusive,
    Fixed,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    TournamentStarted {
        schema: u32,
        engines: [String; 2],
        total_games: usize,
        games_played: usize,
        resumed: bool,
        variant: String,
        #[serde(rename = "type")]
        tournament_type: String,
        concurrency: usize,
        sprt: bool,
        pgn: String,
    },
    GameStarted {
        game: usize,
        round: usize,
        white: String,
        black: String,
        start_fen: String,
        opening: Vec<String>,
        white_tc: String,
        black_tc: String,
    },
    GameFinished {
        game: usize,
        result: String,
        termination: String,
        reason: String,
        pgn_game_id: Option<usize>,
    },
    GameAborted {
        game: usize,
        reason: String,
    },
    TournamentFinished {
        reason: String,
        resumable: bool,
    },
}

pub fn run(
    dir: &Path,
    fastchess: &Path,
    candidate: &Path,
    champion: &Path,
    pairs: usize,
    attempt: Option<usize>,
    concurrency: usize,
) -> Result<Report> {
    play(
        dir,
        fastchess,
        candidate,
        Opponent::Network(champion, attempt),
        pairs,
        concurrency,
    )
}

pub fn benchmark(
    dir: &Path,
    fastchess: &Path,
    network: &Path,
    reference: &Path,
    pairs: usize,
) -> Result<Report> {
    play(
        dir,
        fastchess,
        network,
        Opponent::Blunder(reference),
        pairs,
        1,
    )
}

enum Opponent<'a> {
    Network(&'a Path, Option<usize>),
    Blunder(&'a Path),
}

fn play(
    dir: &Path,
    fastchess: &Path,
    candidate: &Path,
    opponent: Opponent<'_>,
    pairs: usize,
    concurrency: usize,
) -> Result<Report> {
    let (champion, attempt, clock) = match opponent {
        Opponent::Network(path, attempt) => (path, attempt, CLOCK),
        Opponent::Blunder(path) => (path, None, crate::ratings::CLOCK),
    };
    if pairs == 0 || concurrency == 0 || pairs.checked_mul(2).is_none() || attempt == Some(0) {
        return Err("match requires a valid pair count and a nonzero SPRT attempt".into());
    }
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().ok_or("engine executable path is not UTF-8")?;
    let fastchess = fastchess.canonicalize()?;
    let mut cmd = Command::new(fastchess);
    cmd.current_dir(dir);
    for (name, network) in [(CANDIDATE, candidate), (CHAMPION, champion)] {
        let network = network.canonicalize()?;
        let network = network.to_str().ok_or("network path is not UTF-8")?;
        if name == CHAMPION && matches!(opponent, Opponent::Blunder(_)) {
            cmd.env("GOMAXPROCS", "1");
            cmd.args([
                "-engine",
                &format!("name={name}"),
                &format!("cmd={network}"),
            ]);
            continue;
        }
        if network.contains('"') || network.ends_with('\\') || network.chars().any(char::is_control)
        {
            return Err(format!("fastchess cannot quote the network path {network:?}").into());
        }
        cmd.args(["-engine", &format!("name={name}"), &format!("cmd={exe}")]);
        cmd.arg(format!("args=engine \"{network}\""));
        cmd.arg("option.Threads=1");
    }
    cmd.args([
        "-each",
        &format!("tc={clock}"),
        "option.Hash=4",
        "-rounds",
        &pairs.to_string(),
        "-games",
        "2",
        "-concurrency",
        &concurrency.to_string(),
        "-openings",
        "file=openings.epd",
        "format=epd",
        "order=sequential",
        "-report",
        "penta=true",
        "-pgnout",
        &format!("file={PGN}"),
        "append=false",
        "-events",
        "file=-",
        "info=false",
    ]);
    if let Some(n) = attempt {
        let n = n as f64;
        let alpha = 0.05 / (n * (n + 1.0));
        cmd.args([
            "-sprt",
            "elo0=0",
            "elo1=25",
            &format!("alpha={alpha:e}"),
            "beta=0.05",
            "model=logistic",
        ]);
    }

    let mut log = File::create(dir.join(LOG))?;
    let mut events = BufWriter::new(File::create(dir.join(EVENTS))?);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(log.try_clone()?)
        .spawn()?;
    let stdout = child.stdout.take().expect("fastchess stdout is piped");
    let copied =
        save_stdout(BufReader::new(stdout), &mut log, &mut events).and_then(|()| events.flush());
    if copied.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    copied?;
    if !status.success() {
        return Err(format!(
            "fastchess exited with {status}. See {}",
            dir.join(LOG).display()
        )
        .into());
    }

    if matches!(opponent, Opponent::Blunder(_)) {
        return benchmark_evidence(dir, pairs, &crate::series::digest(candidate)?);
    }
    evidence(
        dir,
        pairs,
        attempt.is_some(),
        &crate::series::digest(candidate)?,
        &crate::series::digest(champion)?,
    )
}

pub fn evidence(
    dir: &Path,
    pairs: usize,
    sprt: bool,
    candidate: &str,
    champion: &str,
) -> Result<Report> {
    check(
        dir,
        pairs,
        sprt,
        CLOCK,
        candidate,
        &format!("requin NNUE {champion}"),
    )
}

pub fn benchmark_evidence(dir: &Path, pairs: usize, candidate: &str) -> Result<Report> {
    check(
        dir,
        pairs,
        false,
        crate::ratings::CLOCK,
        candidate,
        "Blunder 5.0.0",
    )
}

fn check(
    dir: &Path,
    pairs: usize,
    sprt: bool,
    clock: &str,
    candidate: &str,
    opponent: &str,
) -> Result<Report> {
    let book = fs::read_to_string(dir.join("openings.epd"))?;
    let openings = book
        .lines()
        .map(canonical_opening)
        .collect::<Result<Vec<_>>>()?;
    if openings.len() != pairs {
        return Err("openings.epd must contain one position for each pair".into());
    }
    let (report, games) = parse_events(
        BufReader::new(File::open(dir.join(EVENTS))?),
        &openings,
        sprt,
        clock,
    )
    .map_err(|err| format!("{}: {err}", dir.join(EVENTS).display()))?;
    validate_pgn(
        BufReader::new(File::open(dir.join(PGN))?),
        &games,
        [&format!("requin NNUE {candidate}"), opponent],
    )?;
    Ok(report)
}

fn canonical_opening(fen: &str) -> Result<String> {
    if !matches!(fen.split_ascii_whitespace().count(), 4 | 6) {
        return Err(format!("expected a four-field EPD or six-field FEN, got {fen:?}").into());
    }
    let position: Chess = Epd::from_ascii(fen.as_bytes())?.into_position(CastlingMode::Standard)?;
    Ok(Epd::from_position(&position, EnPassantMode::Legal).to_string())
}

fn save_stdout(
    mut stdout: impl BufRead,
    mut log: impl Write,
    mut events: impl Write,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    while stdout.read_until(b'\n', &mut line)? != 0 {
        if !line.starts_with(b"{\"event\":") {
            log.write_all(&line)?;
        } else if !line.starts_with(b"{\"event\":\"move\",") {
            events.write_all(&line)?;
        }
        line.clear();
    }
    Ok(())
}

/// Scores complete pairs only. Concurrent games may interleave, and an SPRT verdict may
/// leave the other running games unfinished.
fn parse_events(
    input: impl BufRead,
    openings: &[impl AsRef<str>],
    sprt: bool,
    clock: &str,
) -> Result<(Report, BTreeSet<usize>)> {
    let mut events = input
        .lines()
        .enumerate()
        .map(|(index, line)| -> Result<Event> {
            Ok(serde_json::from_str(&line?)
                .map_err(|err| format!("event line {}: {err}", index + 1))?)
        });
    let Some(Event::TournamentStarted {
        schema: 1,
        engines,
        total_games,
        games_played: 0,
        resumed: false,
        variant,
        tournament_type,
        concurrency: concurrency @ 1..,
        sprt: started_sprt,
        pgn,
    }) = events.next().transpose()?
    else {
        return Err("missing or invalid tournament start".into());
    };
    if engines != [CANDIDATE, CHAMPION]
        || total_games != openings.len() * 2
        || variant != "standard"
        || tournament_type != "roundrobin"
        || started_sprt != sprt
        || pgn != PGN
    {
        return Err("unexpected tournament settings".into());
    }

    let mut running = BTreeSet::new();
    let mut started = BTreeSet::new();
    let mut aborted = false;
    let mut scores = BTreeMap::new();
    while let Some(event) = events.next().transpose()? {
        match event {
            Event::GameStarted {
                game,
                round,
                white,
                black,
                start_fen,
                opening,
                white_tc,
                black_tc,
            } => {
                let index = game.checked_sub(1).ok_or("game zero")?;
                let (expected_white, expected_black) = if index % 2 == 0 {
                    (CANDIDATE, CHAMPION)
                } else {
                    (CHAMPION, CANDIDATE)
                };
                if aborted
                    || !started.insert(game)
                    || !running.insert(game)
                    || running.len() > concurrency
                    || game > started.len() + concurrency
                    || round != index / 2 + 1
                    || white != expected_white
                    || black != expected_black
                    || !opening.is_empty()
                    || white_tc != clock
                    || black_tc != clock
                    || !openings.get(index / 2).is_some_and(|epd| {
                        epd.as_ref()
                            .split_ascii_whitespace()
                            .eq(start_fen.split_ascii_whitespace().take(4))
                    })
                {
                    return Err(format!(
                        "unexpected tournament pairing or opening for game {game}"
                    )
                    .into());
                }
            }
            Event::GameFinished {
                game,
                result,
                termination,
                reason,
                pgn_game_id,
            } => {
                if !running.remove(&game) || pgn_game_id != Some(game) {
                    return Err(format!("missing start or PGN for game {game}").into());
                }
                let score = game_score(&result, &termination, &reason, game, game % 2 == 1)?;
                scores.insert(game, score);
            }
            Event::GameAborted { game, reason } => {
                if !sprt || !running.remove(&game) {
                    return Err(format!("game {game} aborted: {reason}").into());
                }
                aborted = true;
            }
            Event::TournamentFinished { reason, resumable } => {
                if resumable || events.next().is_some() {
                    return Err("invalid tournament completion".into());
                }
                let is_complete = scores.len() == total_games;
                let verdict = match (reason.as_str(), sprt) {
                    ("sprt_h1", true) => Verdict::Promote,
                    ("sprt_h0", true) => Verdict::Reject,
                    ("completed", true) if is_complete => Verdict::Inconclusive,
                    ("completed", false) if is_complete => Verdict::Fixed,
                    _ => {
                        return Err(format!(
                            "tournament stopped after {}/{total_games} games ({reason})",
                            scores.len()
                        )
                        .into());
                    }
                };
                let report = tally(&scores, verdict);
                if report.penta.iter().sum::<usize>() == 0 {
                    return Err("tournament finished without a complete pair".into());
                }
                return Ok((report, scores.into_keys().collect()));
            }
            Event::TournamentStarted { .. } => {
                return Err("tournament started twice".into());
            }
        }
    }
    Err("missing tournament completion event".into())
}

fn tally(scores: &BTreeMap<usize, usize>, verdict: Verdict) -> Report {
    let mut report = Report {
        wins: 0,
        draws: 0,
        losses: 0,
        penta: [0; 5],
        verdict,
    };
    for (&game, &first) in scores.iter().filter(|(game, _)| *game % 2 == 1) {
        let Some(&second) = scores.get(&(game + 1)) else {
            continue;
        };
        for score in [first, second] {
            match score {
                0 => report.losses += 1,
                1 => report.draws += 1,
                _ => report.wins += 1,
            }
        }
        report.penta[first + second] += 1;
    }
    report
}

fn game_score(
    result: &str,
    termination: &str,
    reason: &str,
    game_id: usize,
    candidate_white: bool,
) -> Result<usize> {
    if termination == "time_forfeit" {
        let (loser, score) = match result {
            "1-0" => ("Black", 2),
            "0-1" => ("White", 0),
            _ => return Err(format!("invalid timeout result for game {game_id}").into()),
        };
        if reason
            .strip_prefix(&format!("{loser} loses on time ("))
            .and_then(|s| s.strip_suffix("ms overrun)"))
            .and_then(|ms| ms.parse::<u64>().ok())
            .is_none()
        {
            return Err(format!("inconsistent timeout for game {game_id}").into());
        }
        return Ok(if candidate_white { score } else { 2 - score });
    }
    if termination != "normal" {
        return Err(format!("game {game_id} ended abnormally ({termination}): {reason}").into());
    }
    let white_score = match (result, reason) {
        ("1-0", "White mates") => 2,
        ("0-1", "Black mates") => 0,
        (
            "1/2-1/2",
            "Draw by insufficient mating material"
            | "Draw by 3-fold repetition"
            | "Draw by fifty moves rule"
            | "Draw by stalemate",
        ) => 1,
        _ => {
            return Err(
                format!("invalid normal result for game {game_id}: {result} ({reason})").into(),
            );
        }
    };
    Ok(if candidate_white {
        white_score
    } else {
        2 - white_score
    })
}

fn validate_pgn(pgn: impl BufRead, games: &BTreeSet<usize>, fingerprints: [&str; 2]) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut expected: Vec<String> = Vec::new();
    for line in pgn.lines() {
        let line = line?;
        if let Some(id) = line.strip_prefix("[GameId \"") {
            let id: usize = id.trim_end_matches("\"]").parse()?;
            if !expected.is_empty() || !games.contains(&id) || !seen.insert(id) {
                return Err(format!("{PGN} has an unexpected game: {line}").into());
            }
            let white = (id + 1) % 2;
            expected = vec![
                format!("[EngineBlackName \"{}\"]", fingerprints[1 - white]),
                format!("[EngineWhiteName \"{}\"]", fingerprints[white]),
            ];
        } else if (line.starts_with("[EngineWhiteName ") || line.starts_with("[EngineBlackName "))
            && expected.pop().as_ref() != Some(&line)
        {
            return Err(format!("{PGN} has an unexpected engine: {line}").into());
        }
    }
    if !expected.is_empty() || seen != *games {
        return Err(format!("{PGN} is missing completed games").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const OPENINGS: [&str; 2] = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -",
    ];

    fn transcript(sprt: bool) -> Vec<Value> {
        let mut events = vec![json!({
            "event": "tournament_started", "schema": 1, "version": "alpha 1.8.3",
            "engines": ["Candidate", "Champion"], "total_games": 4, "games_played": 0,
            "resumed": false, "variant": "standard", "type": "roundrobin",
            "concurrency": 1, "sprt": sprt, "thinking": false, "pgn": "games.pgn",
        })];
        let outcomes = [
            ("1-0", "White mates"),
            ("0-1", "Black mates"),
            ("0-1", "Black mates"),
            ("1/2-1/2", "Draw by 3-fold repetition"),
        ];
        for (index, (result, reason)) in outcomes.into_iter().enumerate() {
            let round = index / 2 + 1;
            let game = index + 1;
            let (white, black) = if game % 2 == 1 {
                ("Candidate", "Champion")
            } else {
                ("Champion", "Candidate")
            };
            events.push(json!({
                "event": "game_started", "game": game, "round": round, "white": white, "black": black,
                "start_fen": format!("{} 0 1", OPENINGS[round - 1]), "opening": [], "wtime": null, "btime": null,
                "tc": CLOCK, "white_tc": CLOCK, "black_tc": CLOCK,
            }));
            events.push(json!({
                "event": "game_finished", "game": game, "result": result, "termination": "normal",
                "reason": reason, "plies": 48, "pgn_game_id": game,
            }));
        }
        events.push(
            json!({"event": "tournament_finished", "reason": "completed", "resumable": false}),
        );
        events
    }

    fn read(events: &[Value], sprt: bool) -> Result<Report> {
        let text = events
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        parse_events(text.as_bytes(), &OPENINGS, sprt, CLOCK).map(|(report, _)| report)
    }

    #[test]
    fn reports_candidate_results_across_swapped_colors() {
        for (sprt, verdict) in [(false, Verdict::Fixed), (true, Verdict::Inconclusive)] {
            assert_eq!(
                read(&transcript(sprt), sprt).unwrap(),
                Report {
                    wins: 2,
                    draws: 1,
                    losses: 1,
                    penta: [0, 1, 0, 0, 1],
                    verdict,
                }
            );
        }
    }

    #[test]
    fn sprt_can_stop_early_only_after_a_pair() {
        for (reason, verdict) in [("sprt_h0", Verdict::Reject), ("sprt_h1", Verdict::Promote)] {
            let mut events = transcript(true);
            events.truncate(5);
            let end = json!({"event": "tournament_finished", "reason": reason, "resumable": false});
            events.push(end.clone());
            assert_eq!(read(&events, true).unwrap().verdict, verdict);
            events.truncate(3);
            events.push(end);
            assert!(read(&events, true).is_err());
        }
    }

    #[test]
    fn concurrent_games_score_complete_pairs_only() {
        let base = transcript(true);
        let mut events: Vec<_> = [0, 1, 3, 4, 5, 2, 6].map(|i| base[i].clone()).into();
        let end = json!({"event": "tournament_finished", "reason": "sprt_h1", "resumable": false});
        let abort = json!({"event": "game_aborted", "game": 4, "reason": "stopped"});
        events.extend([base[7].clone(), abort, end]);
        assert!(
            read(&events, true).is_err(),
            "two games ran at concurrency one"
        );
        events[0]["concurrency"] = json!(2);
        let report = read(&events, true).unwrap();
        assert_eq!((report.wins, report.draws, report.losses), (2, 0, 0));
        assert_eq!(report.penta, [0, 0, 0, 0, 1]);
        events[9]["reason"] = json!("completed");
        assert!(read(&events, true).is_err());
    }

    #[test]
    fn clock_loss_must_match_the_losing_color() {
        let mut events = transcript(false);
        events[2]["termination"] = json!("time_forfeit");
        events[2]["result"] = json!("0-1");
        events[2]["reason"] = json!("White loses on time (2ms overrun)");
        assert!(read(&events, false).is_ok());
        events[2]["result"] = json!("1-0");
        assert!(read(&events, false).is_err());
    }

    #[test]
    fn rejects_faults_and_missing_games() {
        for (index, key, replacement) in [
            (0, "engines", json!(["Other", "Champion"])),
            (3, "white", json!("Candidate")),
            (3, "start_fen", json!(OPENINGS[1])),
            (3, "round", json!(2)),
            (3, "white_tc", json!("-")),
            (3, "black_tc", json!("1+0.02")),
            (4, "game", json!(1)),
            (4, "termination", json!("time_forfeit")),
            (4, "termination", json!("illegal_move")),
            (4, "termination", json!("adjudication")),
            (4, "pgn_game_id", Value::Null),
            (4, "result", json!("*")),
            (9, "reason", json!("interrupted")),
            (9, "reason", json!("sprt_h1")),
            (9, "resumable", json!(true)),
        ] {
            let mut events = transcript(false);
            events[index][key] = replacement;
            assert!(
                read(&events, false).is_err(),
                "accepted {key} in event {index}"
            );
        }
        let events = transcript(false);
        assert!(read(&events[..9], false).is_err());
        let mut short = events[..5].to_vec();
        short.push(events[9].clone());
        assert!(read(&short, false).is_err());
        let mut aborted = events;
        aborted[4] = json!({"event": "game_aborted", "game": 2, "reason": "failed"});
        assert!(read(&aborted, false).is_err());
    }

    #[test]
    fn saves_lifecycle_events_and_human_log_without_moves() {
        let stdout = b"Started game 1\n{\"event\":\"game_started\",\"game\":1}\n\
            {\"event\":\"move\",\"game\":1}\nFinished game 1\n";
        let mut log = Vec::new();
        let mut events = Vec::new();
        save_stdout(&stdout[..], &mut log, &mut events).unwrap();
        assert_eq!(log, b"Started game 1\nFinished game 1\n");
        assert_eq!(events, b"{\"event\":\"game_started\",\"game\":1}\n");
    }

    #[test]
    fn requires_each_reported_game_in_the_pgn() {
        let pgn = b"[GameId \"1\"]\n[EngineWhiteName \"requin NNUE a\"]\n[EngineBlackName \"requin NNUE b\"]\n";
        let names = ["requin NNUE a", "requin NNUE b"];
        assert!(validate_pgn(&pgn[..], &BTreeSet::from([1]), names).is_ok());
        assert!(validate_pgn(&pgn[..], &BTreeSet::from([1, 2]), names).is_err());
        assert!(validate_pgn(&pgn[..], &BTreeSet::from([1]), [names[1], names[0]]).is_err());
    }

    #[test]
    fn accepts_fen_that_names_an_uncapturable_en_passant_square() {
        let input = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        assert_eq!(canonical_opening(input).unwrap(), OPENINGS[1]);
        assert_eq!(canonical_opening(OPENINGS[1]).unwrap(), OPENINGS[1]);
    }
}
