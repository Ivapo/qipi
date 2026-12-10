//! The check that keeps a live list current (qp-001 §2.11): has the clipboard or the
//! records directory changed since it last looked?
//!
//! It reads two values that are not content, the clipboard's change count and one `stat`
//! of the records directory, and reads the clipboard's data only when the count moved. It
//! never sleeps or blocks and holds no timer: the caller decides when it runs, and what a
//! failure means. It knows nothing of the terminal, the list or "today".

use std::fs::{self, FileType};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::clipboard::Clipboard;

/// How often the caller runs the check.
pub const PERIOD: Duration = Duration::from_millis(500);

/// What the check did with the clipboard's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    /// Not read: the count did not move and no second read was due.
    Unread,
    /// Read, and the clipboard holds no plain text.
    NoText,
    /// Read: these bytes.
    Bytes(Vec<u8>),
}

impl Data {
    /// The bytes read, or `None` for no text. `None` also for not read, so ask
    /// `was_read` first.
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Data::Bytes(bytes) => Some(bytes),
            Data::Unread | Data::NoText => None,
        }
    }

    pub fn was_read(&self) -> bool {
        *self != Data::Unread
    }
}

/// What one check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub clipboard: Data,
    /// True when `clipboard` is the second read after a read that found no text, rather
    /// than the first read after the count moved.
    pub second_read: bool,
    /// True when the records directory's state differs from the last one seen.
    pub records: bool,
}

/// The records directory's state: one `stat` of its path, following symlinks.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DirState {
    Absent,
    Present {
        file_type: FileType,
        modified: Option<SystemTime>,
    },
    Error {
        kind: io::ErrorKind,
        code: Option<i32>,
    },
}

fn dir_state(path: &Path) -> DirState {
    match fs::metadata(path) {
        Ok(metadata) => DirState::Present {
            file_type: metadata.file_type(),
            modified: metadata.modified().ok(),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirState::Absent,
        Err(error) => DirState::Error {
            kind: error.kind(),
            code: error.raw_os_error(),
        },
    }
}

/// The check. It starts with nothing seen, so its first call finds both changed.
pub struct Watch {
    records_dir: PathBuf,
    count: Option<isize>,
    dir: Option<DirState>,
    /// The first read after the count moved found no text, so the next check reads once
    /// more: a copy is a clear, which raises the count, then a set, which does not.
    second_read_due: bool,
}

impl Watch {
    pub fn new(records_dir: &Path) -> Self {
        Watch {
            records_dir: records_dir.to_path_buf(),
            count: None,
            dir: None,
            second_read_due: false,
        }
    }

    /// Reads the count and the directory's state and stores them before reading anything
    /// else, so a change that lands after this moment is caught by the next call.
    pub fn check(&mut self, clipboard: &dyn Clipboard) -> Changes {
        let count = clipboard.change_count();
        let dir = dir_state(&self.records_dir);
        let count_moved = self.count != Some(count);
        let records = self.dir.as_ref() != Some(&dir);
        self.count = Some(count);
        self.dir = Some(dir);

        let read = || match clipboard.read() {
            Some(bytes) => Data::Bytes(bytes),
            None => Data::NoText,
        };
        let (clipboard, second_read) = if count_moved {
            let first = read();
            // Only the first read after a move arms a second one.
            self.second_read_due = first == Data::NoText;
            (first, false)
        } else if self.second_read_due {
            self.second_read_due = false;
            (read(), true)
        } else {
            (Data::Unread, false)
        };
        Changes {
            clipboard,
            second_read,
            records,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::memory::MemClipboard;
    use crate::records::{self, sample};
    use time::macros::datetime;

    fn records_dir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let records = dir.path().join("records");
        (dir, records)
    }

    #[test]
    fn a9_the_first_call_finds_both_changed_and_reads_once() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::holding(b"hello\n");
        let mut watch = Watch::new(&records);
        let changes = watch.check(&clipboard);
        assert_eq!(changes.clipboard, Data::Bytes(b"hello\n".to_vec()));
        assert!(changes.records && !changes.second_read);
        assert_eq!(clipboard.data_reads(), 1);
    }

    #[test]
    fn a9_the_first_call_on_an_empty_clipboard_reads_no_text() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::new();
        let mut watch = Watch::new(&records);
        assert_eq!(watch.check(&clipboard).clipboard, Data::NoText);
        assert_eq!(watch.check(&clipboard).clipboard, Data::NoText);
        assert_eq!(watch.check(&clipboard).clipboard, Data::Unread);
        assert_eq!(clipboard.data_reads(), 2, "one second read, then none");
    }

    #[test]
    fn a9_nothing_changed_reads_nothing() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::holding(b"hello\n");
        let mut watch = Watch::new(&records);
        watch.check(&clipboard);
        for _ in 0..5 {
            let changes = watch.check(&clipboard);
            assert_eq!(changes.clipboard, Data::Unread);
            assert!(!changes.records);
        }
        assert_eq!(clipboard.data_reads(), 1);
        assert_eq!(clipboard.count_reads(), 6);
    }

    #[test]
    fn a9_another_programs_copy_is_read() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::new();
        let mut watch = Watch::new(&records);
        watch.check(&clipboard);
        clipboard.copied_by_other(b"other\n");
        let changes = watch.check(&clipboard);
        assert_eq!(changes.clipboard, Data::Bytes(b"other\n".to_vec()));
        assert!(!changes.records);
    }

    #[test]
    fn a9_a_check_between_clear_and_set_reads_again_once() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::holding(b"before\n");
        let mut watch = Watch::new(&records);
        watch.check(&clipboard);

        clipboard.clear();
        let between = watch.check(&clipboard);
        assert_eq!(between.clipboard, Data::NoText);
        clipboard.set_without_raise(b"after\n");
        let next = watch.check(&clipboard);
        assert_eq!(next.clipboard, Data::Bytes(b"after\n".to_vec()));
        assert!(next.second_read);
        let reads = clipboard.data_reads();
        assert_eq!(watch.check(&clipboard).clipboard, Data::Unread);
        assert_eq!(clipboard.data_reads(), reads);
    }

    #[test]
    fn a9_a_clipboard_left_without_text_is_read_exactly_once_more() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::holding(b"before\n");
        let mut watch = Watch::new(&records);
        watch.check(&clipboard);
        clipboard.clear();
        assert_eq!(watch.check(&clipboard).clipboard, Data::NoText);
        let reads = clipboard.data_reads();
        let later: Vec<Data> = (0..5).map(|_| watch.check(&clipboard).clipboard).collect();
        assert_eq!(later[0], Data::NoText);
        assert!(later[1..].iter().all(|read| *read == Data::Unread));
        assert_eq!(clipboard.data_reads(), reads + 1);
    }

    #[test]
    fn a9_a_new_record_or_a_temporary_file_changes_the_directory() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::new();
        let mut watch = Watch::new(&records);
        assert!(watch.check(&clipboard).records, "first call");
        assert!(!watch.check(&clipboard).records, "absent, still absent");

        let record = sample("a\n", "/w/a", "/w/a/a.txt", datetime!(2026-12-05 10:00 UTC));
        records::write(&records, &record, 1).unwrap();
        assert!(watch.check(&clipboard).records, "created with a record");
        assert!(!watch.check(&clipboard).records);

        std::fs::write(records.join(".tmp-something.json"), b"{").unwrap();
        assert!(watch.check(&clipboard).records, "a temporary file");
        assert!(!watch.check(&clipboard).records);
    }

    #[test]
    fn a9_a_file_in_place_of_the_directory_is_a_state() {
        let (_dir, records) = records_dir();
        let clipboard = MemClipboard::new();
        let mut watch = Watch::new(&records);
        std::fs::create_dir(&records).unwrap();
        watch.check(&clipboard);
        std::fs::remove_dir(&records).unwrap();
        std::fs::write(&records, b"not a directory").unwrap();
        assert!(watch.check(&clipboard).records);
        assert!(!watch.check(&clipboard).records);
    }

    /// PR7's cost per check. Run it with `cargo test --release --bins -- --ignored`.
    mod pr7 {
        use std::time::Instant;

        use objc2::msg_send;
        use objc2_app_kit::NSPasteboard;
        use objc2_foundation::NSString;

        use super::*;
        use crate::clipboard::MacPasteboard;
        use crate::targets::{PasteboardTarget, TEST_PREFIX};

        struct Released(String);

        impl Drop for Released {
            fn drop(&mut self) {
                let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&self.0));
                // Not bound by objc2-app-kit 0.3.2.
                let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
            }
        }

        #[test]
        #[ignore = "PR7 measurement: cargo test --release --bins -- --ignored --nocapture"]
        fn pr7_an_unchanged_check_on_a_named_pasteboard() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let name = format!("{TEST_PREFIX}pr7-{}-{nanos}", std::process::id());
            let _released = Released(name.clone());
            let clipboard = MacPasteboard::new(&PasteboardTarget::Named(name)).unwrap();
            assert!(clipboard.write(b"something on the clipboard\n"));

            let (_dir, records) = records_dir();
            let base = datetime!(2026-12-01 09:00 UTC);
            for i in 0..1000u32 {
                let record = sample(
                    &format!("draft {i}\n"),
                    "/w/project",
                    &format!("/w/project/draft-{i:04}.txt"),
                    base + time::Duration::seconds(i64::from(i) * 37),
                );
                records::write(&records, &record, i).unwrap();
            }
            assert_eq!(std::fs::read_dir(&records).unwrap().count(), 1000);

            let mut watch = Watch::new(&records);
            watch.check(&clipboard);
            let start = Instant::now();
            for _ in 0..1000 {
                let changes = watch.check(&clipboard);
                assert_eq!(changes.clipboard, Data::Unread);
                assert!(!changes.records);
            }
            let mean = start.elapsed() / 1000;
            eprintln!(
                "PR7: unchanged check (change count + one stat), named pasteboard, 1,000 \
                 records: mean {:.1} µs over 1,000 checks; predicted under 100 µs",
                mean.as_secs_f64() * 1e6
            );
        }
    }
}
