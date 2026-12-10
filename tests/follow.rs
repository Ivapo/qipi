//! `qipi --follow` run as a binary and read as a consumer would (qp-001 §2.12): the stream
//! (A13), its other ends (A14), and its reads do not pile up (A15). PR10 and PR12 come
//! from A13, PR11 from its idle variant.

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::World;
use common::stream::Stream;
use serde_json::Value;

const EMPTY: &str = "{\"rows\":[],\"total\":0}";

fn header() -> String {
    format!(
        "{{\"qipi\":\"{}\",\"schema\":1}}",
        env!("CARGO_PKG_VERSION")
    )
}

fn parse(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
}

/// Each row's file name and mark.
fn rows(snapshot: &Value) -> Vec<(String, bool)> {
    snapshot["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let file = row["file"].as_str().unwrap();
            let name = file.rsplit('/').next().unwrap().to_owned();
            (name, row["on_clipboard"].as_bool().unwrap())
        })
        .collect()
}

/// Reads up to `timeout` for the first JSON line for which `wanted` holds, skipping blank
/// lines and other snapshots. Returns it parsed, and when it arrived.
fn wait_for(
    stream: &mut Stream,
    timeout: Duration,
    wanted: impl Fn(&Value) -> bool,
) -> Option<(Value, Instant)> {
    let deadline = Instant::now() + timeout;
    while let Some((line, arrived)) =
        stream.next_line(deadline.saturating_duration_since(Instant::now()))
    {
        if line.is_empty() {
            continue;
        }
        let snapshot = parse(&line);
        if wanted(&snapshot) {
            return Some((snapshot, arrived));
        }
    }
    None
}

/// Opens the stream and takes its header and first snapshot.
fn open(world: &World) -> (Stream, Value) {
    let mut stream = Stream::open(world);
    let (first, _) = stream
        .next_line(Duration::from_secs(5))
        .expect("the header");
    assert_eq!(first, header());
    let (snapshot, _) = stream
        .next_line(Duration::from_secs(2))
        .expect("the first snapshot, unasked");
    (stream, parse(&snapshot))
}

fn ms(duration: Duration) -> String {
    format!("{:.1}", duration.as_secs_f64() * 1000.0)
}

/// A13: the header, the first snapshot unasked, a copy, another program's copies, quiet,
/// keepalives, and the end when the reader goes away.
#[test]
fn a13_the_stream() {
    let world = World::new("a13");
    world.copy("review-the-parser.txt", b"review the parser\n");
    world.copy("next-step.txt", b"next step\n");

    let (mut stream, first) = open(&world);
    assert_eq!(first["total"], 2);
    assert_eq!(
        rows(&first),
        [
            ("next-step.txt".to_owned(), true),
            ("review-the-parser.txt".to_owned(), false)
        ]
    );

    // A copy: within 1 s, a line whose first row is the new record, marked, and no row
    // with other text marked.
    let exited = world.copy("a-new-prompt.txt", b"a new prompt\n");
    let (snapshot, arrived) = wait_for(&mut stream, Duration::from_secs(5), |snapshot| {
        rows(snapshot).first().map(|(name, _)| name.as_str()) == Some("a-new-prompt.txt")
    })
    .expect("a line with the new record");
    let pr10 = arrived.saturating_duration_since(exited);
    assert!(pr10 < Duration::from_secs(1), "the copy took {pr10:?}");
    assert_eq!(snapshot["total"], 3);
    assert_eq!(
        rows(&snapshot),
        [
            ("a-new-prompt.txt".to_owned(), true),
            ("next-step.txt".to_owned(), false),
            ("review-the-parser.txt".to_owned(), false)
        ]
    );

    // Another program's copy: within 1 s, every mark off.
    world.pasteboard.put(b"other bytes\n");
    let put = Instant::now();
    let (snapshot, arrived) = wait_for(&mut stream, Duration::from_secs(5), |_| true)
        .expect("a line after the clipboard changed");
    assert!(
        arrived.saturating_duration_since(put) < Duration::from_secs(1),
        "took {:?}",
        arrived.saturating_duration_since(put)
    );
    assert!(
        rows(&snapshot).iter().all(|(_, marked)| !marked),
        "{snapshot}"
    );

    // Yet other bytes: the count moves, the line would not, so no JSON line in 2 s.
    world.pasteboard.put(b"yet other bytes\n");
    let quiet = stream.lines_for(Duration::from_secs(2));
    assert!(quiet.iter().all(|(line, _)| line.is_empty()), "{quiet:?}");

    // 11 s with nothing changed: no JSON line, two blank lines.
    let idle = stream.lines_for(Duration::from_secs(11));
    let json = idle.iter().filter(|(line, _)| !line.is_empty()).count();
    let blank = idle.len() - json;
    assert_eq!((json, blank), (0, 2), "{idle:?}");

    // The reader goes away: exit 0 within 6 s.
    let closed = stream.close();
    let (status, exited) = stream
        .exit(Duration::from_secs(6))
        .expect("still running 6 s after its reader closed the pipe");
    assert_eq!(status.code(), Some(0));
    let pr12 = exited.saturating_duration_since(closed);
    assert_eq!(stream.stderr(), "");

    eprintln!(
        "PR10: copy exit to the line holding its row: {} ms; predicted under 600 ms",
        ms(pr10)
    );
    eprintln!(
        "PR12: reader closed to exit 0: {} ms; predicted within 5,500 ms",
        ms(pr12)
    );
}

fn one_line(stderr: &str) {
    assert!(
        stderr.ends_with('\n') && stderr.lines().count() == 1,
        "{stderr:?}"
    );
}

/// A14: `--follow` with anything after it is a usage error.
#[test]
fn a14_follow_with_anything_after_it_exits_2() {
    let world = World::new("a14-usage");
    let mut command = world.qipi();
    command.args(["--follow", "extra"]);
    let mut stream = Stream::spawn(command);
    assert_eq!(
        stream.lines_to_end(Duration::from_secs(5)),
        Vec::<String>::new()
    );
    let (status, _) = stream.exit(Duration::from_secs(5)).unwrap();
    assert_eq!(status.code(), Some(2));
    assert!(stream.stderr().contains("--follow"));
}

/// A14: a regular file where the records directory should be: exit 1 before the first
/// line, stdout empty.
#[test]
fn a14_unreadable_records_end_before_the_first_line() {
    let world = World::new("a14-before");
    fs::write(world.records_dir(), b"not a directory").unwrap();
    let mut stream = Stream::open(&world);
    assert_eq!(
        stream.lines_to_end(Duration::from_secs(5)),
        Vec::<String>::new()
    );
    let (status, _) = stream.exit(Duration::from_secs(5)).unwrap();
    assert_eq!(status.code(), Some(1));
    one_line(&stream.stderr());
}

/// A14: a refusal (qp-001 §2.9) ends it before the first line too.
#[test]
fn a14_a_refusal_ends_before_the_first_line() {
    let world = World::new("a14-refusal");
    let mut command = world.qipi();
    command
        .arg("--follow")
        .env_remove("QIPI_PASTEBOARD")
        .env_remove("QIPI_HOME");
    let mut stream = Stream::spawn(command);
    assert_eq!(
        stream.lines_to_end(Duration::from_secs(5)),
        Vec::<String>::new()
    );
    let (status, _) = stream.exit(Duration::from_secs(5)).unwrap();
    assert_eq!(status.code(), Some(1));
    let stderr = stream.stderr();
    one_line(&stderr);
    assert!(stderr.contains("QIPI_"), "{stderr}");
}

/// A14: the directory removed mid-stream and a regular file put in its place: exit 1, one
/// line on stderr, and after the fixture's snapshot only blank lines or an empty one.
#[test]
fn a14_a_failure_mid_stream() {
    let world = World::new("a14-mid");
    world.copy("review-the-parser.txt", b"review the parser\n");
    let (mut stream, first) = open(&world);
    assert_eq!(first["total"], 1);

    fs::remove_dir_all(world.records_dir()).unwrap();
    fs::write(world.records_dir(), b"not a directory").unwrap();
    let after = stream.lines_to_end(Duration::from_secs(5));
    let (status, _) = stream.exit(Duration::from_secs(5)).unwrap();
    assert_eq!(status.code(), Some(1));
    one_line(&stream.stderr());
    assert!(
        after.iter().all(|line| line.is_empty() || line == EMPTY),
        "{after:?}"
    );
}

/// A15: twenty-five rounds of a short text the stream marks, then 4 MB nothing holds. The
/// child's resident size grows by less than 40 MB from round 5 to round 25.
#[test]
#[ignore = "A15, under a minute: cargo test --test follow -- --ignored"]
fn a15_the_streams_reads_do_not_pile_up() {
    const T: &[u8] = b"the short text\n";
    let world = World::new("a15");
    world.copy("short.txt", T);
    world.pasteboard.put(b"not the short text\n");
    let (mut stream, first) = open(&world);
    assert_eq!(rows(&first), [("short.txt".to_owned(), false)]);

    let marked = |snapshot: &Value| rows(snapshot).iter().any(|(_, marked)| *marked);
    let mut rss = Vec::new();
    for round in 1..=25u8 {
        world.pasteboard.put(T);
        wait_for(&mut stream, Duration::from_secs(2), marked)
            .unwrap_or_else(|| panic!("round {round}: no line with T marked within 2 s"));
        let big = vec![b'a' + round % 26; 4 << 20];
        world.pasteboard.put(&big);
        wait_for(&mut stream, Duration::from_secs(2), |snapshot| {
            !marked(snapshot)
        })
        .unwrap_or_else(|| panic!("round {round}: no line with nothing marked within 2 s"));
        std::thread::sleep(Duration::from_millis(600));
        if round == 5 || round == 25 {
            rss.push(common::rss_kb(stream.child.id()));
        }
    }
    let growth = rss[1] as i64 - rss[0] as i64;
    eprintln!(
        "A15: resident size after round 5 {} KB, after round 25 {} KB, growth {growth} KB; \
         bound under 40 MB",
        rss[0], rss[1]
    );
    assert!(growth < 40 * 1024, "grew {growth} KB");
    stream.close();
    let (status, _) = stream.exit(Duration::from_secs(6)).unwrap();
    assert_eq!(status.code(), Some(0));
}

/// PR11: 60 idle seconds. Counts the JSON and blank lines and reads the child's CPU time.
/// The child is the debug binary, so the figure is an upper bound for a release build.
#[test]
#[ignore = "PR11 measurement, 60 s: cargo test --test follow -- --ignored --nocapture"]
fn pr11_an_idle_stream_for_60_seconds() {
    let world = World::new("pr11");
    world.copy("review-the-parser.txt", b"review the parser\n");
    let (mut stream, _) = open(&world);
    // Past the opening check.
    let settling = stream.lines_for(Duration::from_secs(1));
    assert!(
        settling.iter().all(|(line, _)| line.is_empty()),
        "{settling:?}"
    );

    let pid = stream.child.id();
    let (before, ps_before) = (common::cpu_time(pid), common::ps_time(pid));
    let idle = stream.lines_for(Duration::from_secs(60));
    let (after, ps_after) = (common::cpu_time(pid), common::ps_time(pid));
    let json = idle.iter().filter(|(line, _)| !line.is_empty()).count();
    let blank = idle.len() - json;
    eprintln!(
        "PR11: idle stream, 60 s, debug binary: {json} JSON lines, {blank} blank lines, \
         {:.2} ms of CPU (proc_pid_rusage); ps time {ps_before} -> {ps_after}; predicted 0 \
         JSON lines, 12 ± 1 blank lines, under 60 ms",
        (after - before).as_secs_f64() * 1000.0
    );
    stream.close();
    let (status, _) = stream.exit(Duration::from_secs(6)).unwrap();
    assert_eq!(status.code(), Some(0));
}
