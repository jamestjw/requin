use std::fs;
use std::path::Path;
use std::process::Command;

use requin::nnue::Network;

fn run(path: &Path, epochs: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_requin-training"))
        .arg(path)
        .args(["2", "8", "2", epochs, "42"])
        .env("REQUIN_EVAL_FILE", "missing.nnue")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut actor = Network::decode(&fs::read(path.join("material.nnue")).unwrap()).unwrap();
    let mut fingerprints = Vec::new();
    for generation in ["g1", "g2"] {
        let dir = path.join(generation);
        let summary = fs::read_to_string(dir.join("summary.txt")).unwrap();
        let net = Network::decode(&fs::read(dir.join("network.nnue")).unwrap()).unwrap();
        assert!(summary.contains(&format!("actor={}", actor.fingerprint())));
        assert!(summary.contains(&format!("student={}", net.fingerprint())));
        assert_ne!(net.fingerprint(), actor.fingerprint());
        assert!(dir.join("train.bin").metadata().unwrap().len() > 0);
        fingerprints.push(net.fingerprint().to_owned());
        actor = net;
    }
    fingerprints
}

#[test]
fn seeded_self_play_reproduces_both_generations() {
    let root = std::env::temp_dir().join(format!("requin-training-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let first = run(&root.join("first"), "2");
    assert_eq!(first, run(&root.join("repeat"), "2"));
    let longer = run(&root.join("longer"), "3");
    assert_ne!(first[0], longer[0]);
    assert_eq!(
        fs::read(root.join("first/g1/train.bin")).unwrap(),
        fs::read(root.join("longer/g1/train.bin")).unwrap()
    );
    assert_ne!(
        fs::read(root.join("first/g2/train.bin")).unwrap(),
        fs::read(root.join("longer/g2/train.bin")).unwrap()
    );
    fs::remove_dir_all(root).unwrap();
}
