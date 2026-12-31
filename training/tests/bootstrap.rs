use std::{fs, path::Path, process::Command};

use requin::nnue::Network;

fn trainer() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_requin-training"));
    cmd.env("REQUIN_EVAL_FILE", "missing.nnue")
        .env("REQUIN_SYZYGY_PATH", "missing-tablebases");
    cmd
}

fn start(run: &Path, fast: &Path) -> Command {
    let mut cmd = trainer();
    cmd.arg("start")
        .arg(run)
        .arg(fast)
        .args(["1", "12", "2", "2", "2", "42"]);
    cmd
}

fn ok(cmd: &mut Command) {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn failed_match_never_promotes_or_imports_weights() {
    let dir = std::env::temp_dir().join(format!("failed-match-{}", std::process::id()));
    let invalid = std::env::current_exe().unwrap();
    let run = dir.join("series");
    fs::create_dir(&dir).unwrap();
    let fast = dir.join("not-executable");
    fs::write(&fast, b"invalid").unwrap();
    let output = start(&run, &fast).output().unwrap();
    assert!(!output.status.success());
    assert!(run.join("pending/candidate.nnue").is_file());
    let zero = fs::read(run.join("zero.nnue")).unwrap();
    assert!(zero[28..].iter().all(|&v| v == 0));
    assert_eq!(fs::read(run.join("champion.nnue")).unwrap(), zero);
    assert!(!run.join("attempt-00001").exists());
    let resumed = trainer()
        .arg("resume")
        .arg(&run)
        .arg(invalid)
        .arg("1")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&resumed.stderr).contains("changed"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires FASTCHESS pointing to the documented fastchess build"]
fn capped_matches_retain_the_champion_across_resume() {
    let fast = std::env::var_os("FASTCHESS").unwrap();
    let root = std::env::temp_dir().join(format!("paired games {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let run = root.join("first");
    ok(&mut start(&run, Path::new(&fast)));
    let zero = fs::read(run.join("zero.nnue")).unwrap();
    let first = run.join("attempt-00001");
    let candidate = fs::read(first.join("candidate.nnue")).unwrap();
    assert_ne!(candidate, zero);
    Network::decode(&candidate).unwrap();
    fs::create_dir(run.join("pending")).unwrap();
    ok(trainer().arg("resume").arg(&run).arg(&fast).arg("2"));
    assert_eq!(fs::read(run.join("champion.nnue")).unwrap(), zero);
    let history = fs::read_to_string(run.join("history.tsv")).unwrap();
    assert_eq!(history.matches("Inconclusive").count(), 2);
    let second = run.join("attempt-00002");
    let comparison = root.join("comparison");
    ok(trainer()
        .arg("compare")
        .arg(&first)
        .arg(&second)
        .arg(&comparison)
        .arg(&fast)
        .args(["3", "2", "912350"]));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(comparison.join("comparison.json")).unwrap()).unwrap();
    assert_eq!(report["same_data"], false);
    assert_eq!(report["match"]["verdict"], "Fixed");
    assert_eq!(fs::read(run.join("champion.nnue")).unwrap(), zero);
    assert_ne!(
        fs::read(first.join("openings.epd")).unwrap(),
        fs::read(second.join("openings.epd")).unwrap()
    );
    let repeat = root.join("repeat");
    ok(&mut start(&repeat, Path::new(&fast)));
    assert_eq!(
        fs::read(repeat.join("attempt-00001/candidate.nnue")).unwrap(),
        candidate
    );
    fs::write(first.join("fresh.bin"), b"corrupt").unwrap();
    let bad = trainer()
        .arg("resume")
        .arg(&run)
        .arg(&fast)
        .arg("3")
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(!run.join("attempt-00003").exists());
    fs::remove_dir_all(root).unwrap();
}
