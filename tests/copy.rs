//! `qipi copy`, run as a binary against a named test pasteboard and temporary records
//! (qp-001 gates A1, A2, A3, A5 and A6).

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use common::{World, fixture, qipi_binary};

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn the_only_record(world: &World) -> serde_json::Value {
    let files = world.record_files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(
        files[0].extension().is_some_and(|e| e == "json"),
        "{files:?}"
    );
    serde_json::from_slice(&fs::read(&files[0]).unwrap()).unwrap()
}

/// A1: the binary copies the fixture with the locale variables unset, and the test's own
/// read of the pasteboard equals the fixture's bytes.
fn round_trip(name: &str) {
    let world = World::new(&format!("a1-{name}"));
    let path = fixture(name);
    let expected = fs::read(&path).unwrap();
    let output = world.qipi().arg("copy").arg(&path).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        world.pasteboard.read().as_deref(),
        Some(&expected[..]),
        "{name}"
    );
    let record = the_only_record(&world);
    assert_eq!(
        record["text"].as_str().unwrap().as_bytes(),
        &expected[..],
        "{name}"
    );
    assert_eq!(
        record["file"],
        path.to_str().unwrap(),
        "an absolute argument is kept as given"
    );
}

#[test]
fn a1_combining_marks_and_emoji() {
    round_trip("combining.txt");
}

#[test]
fn a1_byte_order_mark() {
    round_trip("bom.txt");
}

#[test]
fn a1_crlf() {
    round_trip("crlf.txt");
}

#[test]
fn a1_no_final_newline() {
    round_trip("no-final-newline.txt");
}

#[test]
fn a1_several_final_newlines() {
    round_trip("final-newlines.txt");
}

#[test]
fn a1_embedded_nul() {
    round_trip("nul.txt");
}

#[test]
fn a1_rtf_header() {
    round_trip("rtf.txt");
}

#[test]
fn a1_eps_header() {
    round_trip("eps.txt");
}

/// A2's run: a relative argument from the working directory, under `umask 000`.
fn copy_relative(world: &World, session_id: Option<&str>) -> Output {
    fs::copy(fixture("crlf.txt"), world.work.join("prompt.txt")).unwrap();
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg("umask 000 && exec \"$0\" copy \"$1\"")
        .arg(qipi_binary())
        .arg("prompt.txt");
    world.configure(&mut command);
    if let Some(value) = session_id {
        command.env("CLAUDE_CODE_SESSION_ID", value);
    }
    command.output().unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a2_record_fields_and_modes() {
    let world = World::new("a2");
    let output = copy_relative(&world, Some("session-a2"));
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let record = the_only_record(&world);
    // `/var` is a link to `/private/var`: the working directory is recorded resolved.
    let cwd = fs::canonicalize(&world.work).unwrap();
    assert_eq!(record["version"], 1);
    assert_eq!(record["cwd"], cwd.to_str().unwrap());
    assert_eq!(record["file"], cwd.join("prompt.txt").to_str().unwrap());
    assert_eq!(record["session_id"], "session-a2");
    assert_eq!(
        record["text"].as_str().unwrap().as_bytes(),
        &fs::read(fixture("crlf.txt")).unwrap()[..]
    );
    let copied_at = record["copied_at"].as_str().unwrap();
    assert!(
        copied_at.len() == "2026-12-05T15:40:12.123456Z".len() && copied_at.ends_with('Z'),
        "{copied_at}"
    );

    assert_eq!(
        mode(&world.records_dir()),
        0o700,
        "records/ under umask 000"
    );
    assert_eq!(
        mode(&world.record_files()[0]),
        0o600,
        "the record under umask 000"
    );
}

#[test]
fn a2_session_id_unset_and_empty_are_null() {
    for (tag, value) in [("a2-unset", None), ("a2-empty", Some(""))] {
        let world = World::new(tag);
        let output = copy_relative(&world, value);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert!(the_only_record(&world)["session_id"].is_null(), "{tag}");
    }
}

const SENTINEL: &[u8] = b"sentinel: what was there before\n";

/// A3: a refused run exits with `code`, leaves the sentinel, and records nothing.
fn refused(tag: &str, args: &[&str], code: i32, piped: Option<&[u8]>) -> String {
    let world = World::new(tag);
    world.pasteboard.put(SENTINEL);
    let mut command = world.qipi();
    command.args(args);
    let output = if let Some(input) = piped {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        // The child may exit before reading; a broken pipe here is fine.
        let _ = child.stdin.take().unwrap().write_all(input);
        child.wait_with_output().unwrap()
    } else {
        command.output().unwrap()
    };
    assert_eq!(
        output.status.code(),
        Some(code),
        "{tag}: {}",
        stderr(&output)
    );
    assert_eq!(world.pasteboard.read().as_deref(), Some(SENTINEL), "{tag}");
    assert!(
        world.record_files().is_empty(),
        "{tag}: {:?}",
        world.record_files()
    );
    stderr(&output)
}

#[test]
fn a3_usage_errors_exit_2() {
    let a = fixture("crlf.txt");
    let b = fixture("bom.txt");
    let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
    refused("a3-none", &["copy"], 2, None);
    refused("a3-dash", &["copy", "-"], 2, None);
    refused("a3-two", &["copy", a, b], 2, None);
    refused("a3-piped", &["copy"], 2, Some(b"piped text\n"));
    let usage = refused("a3-unknown", &["paste"], 2, None);
    assert!(usage.contains("usage"), "{usage}");
}

#[test]
fn a3_file_failures_exit_1() {
    let invalid = refused(
        "a3-invalid",
        &["copy", fixture("invalid-utf8.txt").to_str().unwrap()],
        1,
        None,
    );
    assert!(
        invalid.contains("not valid UTF-8") && invalid.contains("offset 5"),
        "{invalid}"
    );
    let empty = refused(
        "a3-empty",
        &["copy", fixture("empty.txt").to_str().unwrap()],
        1,
        None,
    );
    assert!(empty.contains("is empty"), "{empty}");
    let missing = refused("a3-missing", &["copy", "no-such-prompt.txt"], 1, None);
    assert!(missing.contains("cannot read"), "{missing}");
    let directory = refused(
        "a3-directory",
        &["copy", fixture("").to_str().unwrap()],
        1,
        None,
    );
    assert!(directory.contains("not a regular file"), "{directory}");
}

#[test]
fn a5_records_directory_is_a_file() {
    let world = World::new("a5");
    fs::write(
        world.records_dir(),
        b"a regular file where records/ should be",
    )
    .unwrap();
    let path = fixture("crlf.txt");
    let output = world.qipi().arg("copy").arg(&path).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.contains("is on the clipboard but was not recorded"),
        "{message}"
    );
    assert_eq!(
        world.pasteboard.read().as_deref(),
        Some(&fs::read(&path).unwrap()[..])
    );
}

#[test]
fn a6_debug_binary_without_the_variables_refuses_first() {
    let home = tempfile::tempdir().unwrap();
    let missing = home.path().join("does-not-exist.txt");
    let output = Command::new(qipi_binary())
        .env_clear()
        .env("HOME", home.path())
        .arg("copy")
        .arg(&missing)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.contains("QIPI_PASTEBOARD"),
        "the refusal, not the file: {message}"
    );
    assert!(!message.contains("does-not-exist"), "{message}");
    assert_eq!(
        fs::read_dir(home.path()).unwrap().count(),
        0,
        "HOME is left empty"
    );
}
