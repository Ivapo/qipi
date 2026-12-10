//! `qipi --follow`: the records and the mark as a stream another program reads
//! (qp-001 §2.12).
//!
//! Newline-delimited JSON on stdout: a header, then one line per snapshot, each replacing
//! the one before and written only when it differs from the last, and a bare newline 5 s
//! after the last write. It is show-only: a line carries what a row of the list shows, in
//! the raw form qipi holds it, and neither the text nor the session id. It reuses the
//! list's check (`src/watch.rs:Watch`) and needs no thread: the loop sleeps until the
//! earlier of the next check and the keepalive.

use std::convert::Infallible;
use std::io::{self, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use time::UtcOffset;

use crate::clipboard::Clipboard;
use crate::list::on_clipboard;
use crate::records::{self, COPIED_AT, Named};
use crate::watch::{self, Data, Watch};

/// The schema the header names. A key added later keeps it; a key removed, or one whose
/// meaning changes, raises it.
pub const SCHEMA: u32 = 1;
/// How many records a line carries, newest first.
pub const ROWS: usize = 50;
/// A bare newline goes out this long after the last write, so a reader that has gone away
/// is noticed within one interval.
pub const KEEPALIVE: Duration = Duration::from_secs(5);

#[derive(Serialize)]
struct Header {
    qipi: &'static str,
    schema: u32,
}

/// One snapshot. Field order is the order written.
#[derive(Serialize)]
struct Line<'a> {
    rows: Vec<Row<'a>>,
    total: usize,
}

/// One record. Field order is the order written, and there are no other fields.
#[derive(Serialize)]
struct Row<'a> {
    copied_at: String,
    cwd: &'a str,
    file: &'a str,
    id: &'a str,
    on_clipboard: bool,
}

/// The first line of every stream.
pub fn header() -> String {
    serde_json::to_string(&Header {
        qipi: env!("CARGO_PKG_VERSION"),
        schema: SCHEMA,
    })
    .expect("two plain fields always serialize")
}

/// One snapshot of `records`, which are newest first, marked against `clipboard` (`None`
/// for no text): the newest `ROWS` of them, and how many there are.
pub fn line(records: &[Named], clipboard: Option<&[u8]>) -> io::Result<String> {
    let rows = records
        .iter()
        .take(ROWS)
        .map(|Named { name, record }| {
            Ok(Row {
                copied_at: record
                    .copied_at
                    .to_offset(UtcOffset::UTC)
                    .format(COPIED_AT)
                    .map_err(io::Error::other)?,
                cwd: &record.cwd,
                file: &record.file,
                id: name.strip_suffix(".json").unwrap_or(name),
                on_clipboard: on_clipboard(&record.text, clipboard),
            })
        })
        .collect::<io::Result<Vec<Row>>>()?;
    serde_json::to_string(&Line {
        rows,
        total: records.len(),
    })
    .map_err(io::Error::other)
}

/// What the stream starts from: the first load and the clipboard as the check's first call
/// read it.
pub struct State {
    pub records: Vec<Named>,
    pub clipboard: Option<Vec<u8>>,
}

/// How the stream ended.
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// A write failed because nobody reads the other end: exit 0.
    ReaderGone,
    /// Anything else: one line on stderr, exit 1.
    Failed(String),
}

/// Writes the header and the first snapshot, then runs the check every 500 ms and writes a
/// snapshot when it differs from the last one, and a bare newline 5 s after the last write.
/// Returns only when the stream ends. If the first line cannot be built, nothing is written.
pub fn run(
    out: &mut impl Write,
    clipboard: &dyn Clipboard,
    watch: &mut Watch,
    records_dir: &Path,
    state: State,
) -> End {
    match stream(out, clipboard, watch, records_dir, state) {
        Err(end) => end,
        Ok(never) => match never {},
    }
}

fn stream(
    out: &mut impl Write,
    clipboard: &dyn Clipboard,
    watch: &mut Watch,
    records_dir: &Path,
    mut state: State,
) -> Result<Infallible, End> {
    let build = |state: &State| {
        line(&state.records, state.clipboard.as_deref())
            .map_err(|error| End::Failed(format!("cannot build a line: {error}")))
    };
    let mut last_line = build(&state)?;
    send(out, &header())?;
    send(out, &last_line)?;
    let mut last_write = Instant::now();
    let mut due = last_write + watch::PERIOD;

    loop {
        let wake = due.min(last_write + KEEPALIVE);
        let now = Instant::now();
        if now < wake {
            thread::sleep(wake - now);
        }

        let now = Instant::now();
        if now >= due {
            due = now + watch::PERIOD;
            let changes = watch.check(clipboard);
            let mut rebuild = false;
            match changes.clipboard {
                Data::Unread => {}
                Data::NoText => {
                    state.clipboard = None;
                    rebuild = true;
                }
                Data::Bytes(bytes) => {
                    state.clipboard = Some(bytes);
                    rebuild = true;
                }
            }
            if changes.records {
                // Unlike the list, the stream does not keep its rows and wait: a reader
                // cannot see a status line (end 2).
                state.records = records::load(records_dir)
                    .map_err(|error| {
                        End::Failed(format!(
                            "cannot reload the records in {}: {error}",
                            records_dir.display()
                        ))
                    })?
                    .records;
                rebuild = true;
            }
            if rebuild {
                let line = build(&state)?;
                if line != last_line {
                    send(out, &line)?;
                    last_line = line;
                    last_write = Instant::now();
                }
            }
        }

        if Instant::now() >= last_write + KEEPALIVE {
            send(out, "")?;
            last_write = Instant::now();
        }
    }
}

/// Writes one line and flushes it. Rust ignores `SIGPIPE`, so a reader that has gone away
/// shows as a broken pipe here (end 1).
fn send(out: &mut impl Write, line: &str) -> Result<(), End> {
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|error| match error.kind() {
            io::ErrorKind::BrokenPipe => End::ReaderGone,
            _ => End::Failed(format!("cannot write the stream: {error}")),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::memory::MemClipboard;
    use crate::records::{Record, sample};
    use time::macros::datetime;

    fn named(name: &str, record: Record) -> Named {
        Named {
            name: name.to_owned(),
            record,
        }
    }

    fn value(line: &str) -> serde_json::Value {
        serde_json::from_str(line).unwrap()
    }

    #[test]
    fn a12_the_header() {
        assert_eq!(
            header(),
            format!(
                "{{\"qipi\":\"{}\",\"schema\":1}}",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn a12_a_rows_keys_in_order_and_no_others() {
        let record = sample(
            "next step\n",
            "/w/web-shop",
            "/w/web-shop/notes/next-step.txt",
            datetime!(2026-12-10 16:01:07.412907 UTC),
        );
        let records = [named("20261210T160107.412907Z-4711.json", record)];
        let line = line(&records, Some(b"next step\n")).unwrap();
        assert_eq!(
            line,
            "{\"rows\":[{\"copied_at\":\"2026-12-10T16:01:07.412907Z\",\"cwd\":\"/w/web-shop\",\
             \"file\":\"/w/web-shop/notes/next-step.txt\",\"id\":\"20261210T160107.412907Z-4711\",\
             \"on_clipboard\":true}],\"total\":1}"
        );
        let parsed = value(&line);
        assert_eq!(parsed.as_object().unwrap().len(), 2);
        assert_eq!(parsed["rows"][0].as_object().unwrap().len(), 5);
    }

    #[test]
    fn a12_copied_at_is_utc_with_six_digits() {
        let whole = sample("a\n", "/w", "/w/a.txt", datetime!(2026-12-10 16:01:07 UTC));
        let elsewhere = sample(
            "b\n",
            "/w",
            "/w/b.txt",
            datetime!(2026-12-10 17:01:07.5 +01:00),
        );
        let records = [named("a.json", whole), named("b.json", elsewhere)];
        let parsed = value(&line(&records, None).unwrap());
        assert_eq!(
            parsed["rows"][0]["copied_at"],
            "2026-12-10T16:01:07.000000Z"
        );
        assert_eq!(
            parsed["rows"][1]["copied_at"],
            "2026-12-10T16:01:07.500000Z"
        );
    }

    #[test]
    fn a12_sixty_records_give_fifty_rows_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let records_dir = dir.path().join("records");
        let base = datetime!(2026-12-01 09:00 UTC);
        for i in 0..60u32 {
            let record = sample(
                &format!("draft {i}\n"),
                "/w/project",
                &format!("/w/project/draft-{i:02}.txt"),
                base + time::Duration::minutes(i64::from(i)),
            );
            records::write(&records_dir, &record, i).unwrap();
        }
        let loaded = records::load(&records_dir).unwrap();
        let parsed = value(&line(&loaded.records, None).unwrap());
        assert_eq!(parsed["total"], 60);
        let rows = parsed["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[0]["file"], "/w/project/draft-59.txt");
        assert_eq!(rows[49]["file"], "/w/project/draft-10.txt");
        for (row, named) in rows.iter().zip(&loaded.records) {
            assert_eq!(
                row["id"].as_str().unwrap(),
                named.name.strip_suffix(".json").unwrap()
            );
        }
    }

    #[test]
    fn a12_no_records() {
        assert_eq!(line(&[], None).unwrap(), "{\"rows\":[],\"total\":0}");
        assert_eq!(line(&[], Some(b"x")).unwrap(), "{\"rows\":[],\"total\":0}");
    }

    #[test]
    fn a12_on_clipboard_on_every_matching_record() {
        let at = datetime!(2026-12-10 12:00 UTC);
        let records = [
            named("3.json", sample("same\n", "/w/c", "/w/c/c.txt", at)),
            named("2.json", sample("other\n", "/w/b", "/w/b/b.txt", at)),
            named("1.json", sample("same\n", "/w/a", "/w/a/a.txt", at)),
        ];
        let marks = |clipboard: Option<&[u8]>| -> Vec<bool> {
            value(&line(&records, clipboard).unwrap())["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["on_clipboard"].as_bool().unwrap())
                .collect()
        };
        assert_eq!(marks(Some(b"same\n")), [true, false, true]);
        assert_eq!(marks(Some(b"other\n")), [false, true, false]);
        assert_eq!(marks(Some(b"same")), [false, false, false]);
        assert_eq!(marks(None), [false, false, false]);
    }

    #[test]
    fn a12_a_cwd_with_quote_backslash_newline_and_esc_parses_back_equal() {
        let cwd = "/w/a \"quoted\" back\\slash\nnew line\u{1b}[31m";
        let file = format!("{cwd}/a.txt");
        let records = [named(
            "x.json",
            sample("a\n", cwd, &file, datetime!(2026-12-10 12:00 UTC)),
        )];
        let line = line(&records, None).unwrap();
        assert!(!line.contains('\n') && !line.contains('\u{1b}'), "{line}");
        let parsed = value(&line);
        assert_eq!(parsed["rows"][0]["cwd"], cwd);
        assert_eq!(parsed["rows"][0]["file"], file.as_str());
    }

    #[test]
    fn a12_a_line_holds_no_text_and_no_session_id() {
        let at = datetime!(2026-12-10 12:00 UTC);
        let mut first = sample("the first secret prompt\n", "/w/a", "/w/a/a.txt", at);
        first.session_id = Some("session-aaaa".to_owned());
        let mut second = sample("the second secret prompt\n", "/w/b", "/w/b/b.txt", at);
        second.session_id = Some("session-bbbb".to_owned());
        let records = [named("2.json", second), named("1.json", first)];
        let line = line(&records, Some(b"the first secret prompt\n")).unwrap();
        for absent in [
            "secret prompt",
            "session_id",
            "session-aaaa",
            "session-bbbb",
            "text",
        ] {
            assert!(!line.contains(absent), "{absent} in {line}");
        }
    }

    /// A writer whose every write fails with `kind`.
    struct Failing(io::ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_broken_pipe_ends_the_stream_as_a_reader_gone_and_other_errors_as_failures() {
        let dir = tempfile::tempdir().unwrap();
        let records_dir = dir.path().join("records");
        let clipboard = MemClipboard::new();
        for (kind, end) in [
            (io::ErrorKind::BrokenPipe, End::ReaderGone),
            (
                io::ErrorKind::StorageFull,
                End::Failed(format!(
                    "cannot write the stream: {}",
                    io::Error::from(io::ErrorKind::StorageFull)
                )),
            ),
        ] {
            let mut watch = Watch::new(&records_dir);
            watch.check(&clipboard);
            let state = State {
                records: Vec::new(),
                clipboard: None,
            };
            assert_eq!(
                run(
                    &mut Failing(kind),
                    &clipboard,
                    &mut watch,
                    &records_dir,
                    state
                ),
                end
            );
        }
    }

    /// PR9's measurement. Run it with `cargo test --release --bins -- --ignored`.
    #[test]
    #[ignore = "PR9 measurement: cargo test --release --bins -- --ignored --nocapture"]
    fn pr9_the_first_line_over_a_thousand_records_of_16_kb() {
        let dir = tempfile::tempdir().unwrap();
        let records_dir = dir.path().join("records");
        let base = datetime!(2026-12-01 09:00 UTC);
        let text = |i: usize| {
            let mut text = format!("draft {i:04}: ");
            while text.len() < 16_383 {
                text.push_str("lorem ipsum dolor sit amet ");
            }
            text.truncate(16_383);
            text.push('\n');
            text
        };
        // `cwd` and `file` at 80 bytes each, the most PR9 allows.
        let cwd = format!("/w/{}", "p".repeat(77));
        let file = |i: usize| format!("/w/{}/draft-{i:04}.txt", "q".repeat(62));
        assert_eq!((cwd.len(), file(0).len()), (80, 80));
        for i in 0..1000 {
            let record = sample(
                &text(i),
                &cwd,
                &file(i),
                base + time::Duration::seconds(i as i64 * 37),
            );
            records::write(&records_dir, &record, i as u32).unwrap();
        }
        assert_eq!(text(0).len(), 16_384);

        let ms = |d: Duration| format!("{:.2}", d.as_secs_f64() * 1000.0);
        let mut runs = Vec::new();
        let mut size = 0;
        for _ in 0..5 {
            let clipboard = MemClipboard::holding(text(990).as_bytes());
            let start = Instant::now();
            let mut watch = Watch::new(&records_dir);
            let first = watch.check(&clipboard);
            let loaded = records::load(&records_dir).unwrap();
            let line = line(&loaded.records, first.clipboard.bytes()).unwrap();
            runs.push(start.elapsed());
            size = line.len();
            let parsed = value(&line);
            assert_eq!(parsed["rows"].as_array().unwrap().len(), 50);
            assert_eq!(parsed["total"], 1000);
            assert_eq!(parsed["rows"][9]["on_clipboard"], true);
        }
        eprintln!(
            "PR9: 1,000 records of 16,384 bytes, cwd and file 80 bytes. Load, mark and first \
             line: [{}] ms, predicted under 150 ms. Line: {size} bytes for 50 rows, \
             predicted under 16 KB (16,384 bytes)",
            runs.iter().map(|d| ms(*d)).collect::<Vec<_>>().join(", ")
        );
    }
}
