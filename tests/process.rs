use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

fn start() -> Child {
    Command::new(env!("CARGO_BIN_EXE_requin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn input_that_is_not_utf8_does_not_end_the_session() {
    let mut engine = start();
    let mut input = engine.stdin.take().unwrap();
    input
        .write_all(
            b"setoption name SyzygyPath value /tb/Jos\xe9\r\nisready\r\ngo depth 1\r\nquit\r\n",
        )
        .unwrap();
    let mut replies = String::new();
    let mut output = engine.stdout.take().unwrap();
    output.read_to_string(&mut replies).unwrap();
    assert!(engine.wait().unwrap().success());
    assert!(replies.contains("info string No Syzygy tables found\nreadyok\n"));
    assert_eq!(replies.matches("bestmove").count(), 1);
}

#[test]
fn the_end_of_the_input_stops_an_endless_search() {
    let mut engine = start();
    let mut input = engine.stdin.take().unwrap();
    input.write_all(b"go infinite\n").unwrap();
    drop(input);
    let output = engine.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = String::from_utf8(output.stdout).unwrap();
    assert_eq!(replies.matches("bestmove").count(), 1);
}

#[test]
fn the_engine_exits_when_nobody_reads_its_output() {
    let mut engine = start();
    drop(engine.stdout.take());
    let mut input = engine.stdin.take().unwrap();
    input.write_all(b"go depth 128\n").unwrap();
    assert_eq!(engine.wait().unwrap().code(), Some(1));
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_reported() {
    use std::os::unix::ffi::OsStrExt;

    let output = Command::new(env!("CARGO_BIN_EXE_requin"))
        .arg(std::ffi::OsStr::from_bytes(b"Jos\xe9"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not valid UTF-8"));
}
