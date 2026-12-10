//! `qipi`, the list, run as a binary: with no terminal it refuses (qp-001 gate A3); under a
//! pseudo-terminal it is live (A11), and its reads do not pile up (A16).

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::World;
use common::pty::Screen;

#[test]
fn a3_list_with_its_output_piped_exits_1_without_drawing() {
    let world = World::new("a3-list");
    let output = world.qipi().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "nothing drawn: {:?}",
        output.stdout
    );
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("needs a terminal"), "{message}");
    assert!(!message.contains('\u{1b}'), "{message}");
}

/// Runs `qipi copy` on `name` in the world's working directory, with `text` in it.
/// Returns when the copy has exited.
fn copy(world: &World, name: &str, text: &[u8]) -> Instant {
    let path = world.work.join(name);
    fs::write(&path, text).unwrap();
    let output = world.qipi().arg("copy").arg(&path).output().unwrap();
    let exited = Instant::now();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    exited
}

/// A word of the footer, which shows on the first draw. Within a word every cell differs
/// from a blank one, so the draw writes it as one run.
const FIRST_DRAW_SEEN: &[u8] = b"preview";
const LEAVE_ALTERNATE_SCREEN: &[u8] = b"\x1b[?1049l";

/// A11: under a 120×40 pseudo-terminal, a copy made while the list is open reaches the
/// terminal within 1 s, five times; then q exits 0 and leaves the alternate screen. The
/// delays are PR6's figures.
#[test]
fn a11_copies_reach_the_open_list() {
    let world = World::new("a11");
    // Fixture records, all lowercase: the tokens below are uppercase, and so appear
    // nowhere on the screen before they do.
    copy(&world, "review-the-parser.txt", b"review the parser\n");
    copy(&world, "next-step.txt", b"next step\n");

    let mut screen = Screen::open(&world, 120, 40);
    screen
        .wait_for(0, FIRST_DRAW_SEEN, Duration::from_secs(5))
        .expect("the first draw");

    // Each token's letters appear in no earlier token, row, footer or status text.
    let tokens = ["QQQQ", "WWWW", "XXXX", "ZZZZ", "VVVV"];
    let gaps_ms = [130, 370, 610, 890, 220];
    let mut delays = Vec::new();
    for (token, gap) in tokens.iter().zip(gaps_ms) {
        std::thread::sleep(Duration::from_millis(gap));
        let from = screen.len();
        let exited = copy(
            &world,
            &format!("{token}.txt"),
            format!("{token}\n").as_bytes(),
        );
        let (_, arrived) = screen
            .wait_for(from, token.as_bytes(), Duration::from_secs(5))
            .unwrap_or_else(|| panic!("{token} never reached the terminal"));
        let delay = arrived.saturating_duration_since(exited);
        delays.push(delay);
        assert!(
            delay < Duration::from_secs(1),
            "{token} took {delay:?} after the copy exited"
        );
    }
    let ms: Vec<f64> = delays.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let max = ms.iter().cloned().fold(0.0, f64::max);
    eprintln!(
        "PR6: copy exit to row on the terminal: {} ms; mean {mean:.1} ms, max {max:.1} ms; \
         predicted never over 600 ms, mean 250 ± 150 ms",
        ms.iter()
            .map(|m| format!("{m:.1}"))
            .collect::<Vec<_>>()
            .join(", ")
    );

    let last_draw = screen.len();
    screen.keys(b"q");
    assert_eq!(screen.exit_code(Duration::from_secs(5)), Some(0));
    let tail = screen.output_from(last_draw);
    assert!(
        tail.windows(LEAVE_ALTERNATE_SCREEN.len())
            .any(|window| window == LEAVE_ALTERNATE_SCREEN),
        "the output after the last draw leaves the alternate screen: {:?}",
        String::from_utf8_lossy(&tail)
    );
}

/// A16: twenty-five rounds of a short text the list marks, then 4 MB nothing holds. The
/// child's resident size grows by less than 40 MB from round 5 to round 25.
#[test]
#[ignore = "A16, under a minute: cargo test --test list -- --ignored"]
fn a16_the_lists_reads_do_not_pile_up() {
    const T: &[u8] = b"the short text\n";
    let world = World::new("a16");
    copy(&world, "short.txt", T);
    world.pasteboard.put(b"not the short text\n");

    let mut screen = Screen::open(&world, 120, 40);
    screen
        .wait_for(0, FIRST_DRAW_SEEN, Duration::from_secs(5))
        .expect("the first draw");
    assert!(
        !screen
            .output_from(0)
            .windows(3)
            .any(|w| w == "●".as_bytes()),
        "no mark when the list opens"
    );

    let mut rss = Vec::new();
    for round in 1..=25u8 {
        let from = screen.len();
        world.pasteboard.put(T);
        screen
            .wait_for(from, "●".as_bytes(), Duration::from_secs(2))
            .unwrap_or_else(|| panic!("round {round}: the mark did not land within 2 s"));
        let big = vec![b'a' + round % 26; 4 << 20];
        world.pasteboard.put(&big);
        std::thread::sleep(Duration::from_millis(1100));
        if round == 5 || round == 25 {
            rss.push(screen.rss_kb());
        }
    }
    let growth = rss[1] as i64 - rss[0] as i64;
    eprintln!(
        "A16: resident size after round 5 {} KB, after round 25 {} KB, growth {growth} KB; \
         bound under 40 MB",
        rss[0], rss[1]
    );
    assert!(growth < 40 * 1024, "grew {growth} KB");
    screen.keys(b"q");
    assert_eq!(screen.exit_code(Duration::from_secs(5)), Some(0));
}

/// PR7's 30 idle seconds: the CPU time an open list uses with nothing changing. The child
/// is the debug binary, so the figure is an upper bound for a release build.
#[test]
#[ignore = "PR7 measurement, 30 s: cargo test --test list -- --ignored --nocapture"]
fn pr7_an_idle_list_for_30_seconds() {
    let world = World::new("pr7");
    copy(&world, "review-the-parser.txt", b"review the parser\n");
    let mut screen = Screen::open(&world, 120, 40);
    screen
        .wait_for(0, FIRST_DRAW_SEEN, Duration::from_secs(5))
        .expect("the first draw");
    // Past the opening check and its draw.
    std::thread::sleep(Duration::from_secs(1));
    let (before, ps_before) = (screen.cpu_time(), screen.ps_time());
    let drawn = screen.len();
    std::thread::sleep(Duration::from_secs(30));
    let (after, ps_after) = (screen.cpu_time(), screen.ps_time());
    let used = after - before;
    eprintln!(
        "PR7: idle list, 30 s, debug binary: {:.2} ms of CPU (proc_pid_rusage); ps time \
         {ps_before} -> {ps_after}; {} bytes written meanwhile; predicted under 30 ms",
        used.as_secs_f64() * 1000.0,
        screen.len() - drawn
    );
    screen.keys(b"q");
    assert_eq!(screen.exit_code(Duration::from_secs(5)), Some(0));
}
