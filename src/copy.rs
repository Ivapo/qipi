//! `qipi copy <file>`: check the file, put it on the clipboard, check the clipboard,
//! record it (qp-001 §2.3, §2.4).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;

use crate::clipboard::Clipboard;
use crate::records::{self, Record};

/// What the copy collects from its process, passed in so tests can choose it.
pub struct Context {
    /// The working directory as the system reports it, symlinks resolved.
    pub cwd: PathBuf,
    pub session_id: Option<String>,
    pub now: OffsetDateTime,
    pub pid: u32,
}

/// The exit code and what to print, so the whole outcome is testable without a process.
#[derive(Debug)]
pub struct Report {
    pub code: i32,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

fn failure(message: String) -> Report {
    Report {
        code: 1,
        stdout: None,
        stderr: Some(format!("qipi: {message}")),
    }
}

/// §2.3: a readable regular file (symlinks followed), not empty, valid UTF-8.
fn check(arg: &OsStr) -> Result<String, String> {
    let shown = Path::new(arg).display();
    let metadata = fs::metadata(arg).map_err(|e| format!("cannot read {shown}: {e}"))?;
    if !metadata.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    let bytes = fs::read(arg).map_err(|e| format!("cannot read {shown}: {e}"))?;
    if bytes.is_empty() {
        return Err(format!(
            "{shown} is empty; copying it would only clear the clipboard"
        ));
    }
    String::from_utf8(bytes).map_err(|e| {
        format!(
            "{shown} is not valid UTF-8: the first invalid byte is at offset {}",
            e.utf8_error().valid_up_to()
        )
    })
}

/// The whole flow, in §2.4's order. A failed check still records.
pub fn run(
    arg: &OsStr,
    context: &Context,
    clipboard: &dyn Clipboard,
    records_dir: &Path,
) -> Report {
    let text = match check(arg) {
        Ok(text) => text,
        Err(message) => return failure(message),
    };
    let file = if Path::new(arg).is_absolute() {
        PathBuf::from(arg)
    } else {
        context.cwd.join(arg)
    };

    let written = clipboard.write(text.as_bytes());
    let arrived = written && clipboard.read().as_deref() == Some(text.as_bytes());
    let why_not = if !written {
        "the clipboard refused the write"
    } else {
        "the clipboard read back different bytes"
    };

    let record = Record {
        copied_at: context.now,
        cwd: context.cwd.to_string_lossy().into_owned(),
        session_id: context.session_id.clone(),
        file: file.to_string_lossy().into_owned(),
        text,
    };
    let recorded = records::write(records_dir, &record, context.pid);

    match (arrived, recorded) {
        (true, Ok(_)) => Report {
            code: 0,
            stdout: Some(format!(
                "qipi: {} ({} bytes) is on the clipboard, checked, and recorded",
                Path::new(arg).display(),
                record.text.len()
            )),
            stderr: None,
        },
        (false, Ok(_)) => failure(format!(
            "the text did not arrive on the clipboard ({why_not}), but it is recorded: \
             `qipi` can put it back"
        )),
        (true, Err(error)) => failure(format!(
            "the text is on the clipboard but was not recorded: {error}"
        )),
        (false, Err(error)) => failure(format!(
            "the text did not arrive on the clipboard ({why_not}) and was not recorded: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::memory::MemClipboard;
    use time::macros::datetime;

    struct Setup {
        _dir: tempfile::TempDir,
        file: PathBuf,
        records: PathBuf,
        context: Context,
    }

    fn setup(content: &[u8]) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prompt.txt");
        fs::write(&file, content).unwrap();
        Setup {
            records: dir.path().join("home/records"),
            context: Context {
                cwd: dir.path().to_path_buf(),
                session_id: Some("session-test".to_owned()),
                now: datetime!(2026-12-05 15:40:12.5 UTC),
                pid: 4242,
            },
            file,
            _dir: dir,
        }
    }

    fn the_only_record(records: &Path) -> Record {
        let loaded = records::load(records).unwrap();
        assert_eq!(loaded.skipped, 0);
        assert_eq!(loaded.records.len(), 1);
        loaded.records.into_iter().next().unwrap().record
    }

    #[test]
    fn success_exits_zero_and_records() {
        let s = setup("hello\r\n".as_bytes());
        let clipboard = MemClipboard::new();
        let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
        assert_eq!(report.code, 0, "{report:?}");
        assert!(report.stdout.unwrap().contains("checked, and recorded"));
        assert_eq!(clipboard.read().unwrap(), b"hello\r\n");
        let record = the_only_record(&s.records);
        assert_eq!(record.text, "hello\r\n");
        assert_eq!(record.session_id.as_deref(), Some("session-test"));
    }

    #[test]
    fn a4_read_back_differs() {
        let s = setup(b"the prompt\n");
        let clipboard = MemClipboard::reading_back(b"something else");
        let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
        assert_eq!(report.code, 1);
        let stderr = report.stderr.unwrap();
        assert!(stderr.contains("did not arrive"), "{stderr}");
        assert!(stderr.contains("it is recorded"), "{stderr}");
        assert_eq!(the_only_record(&s.records).text, "the prompt\n");
    }

    #[test]
    fn a4_write_fails() {
        let s = setup(b"the prompt\n");
        let clipboard = MemClipboard::failing_write();
        let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
        assert_eq!(report.code, 1);
        let stderr = report.stderr.unwrap();
        assert!(stderr.contains("did not arrive"), "{stderr}");
        assert!(stderr.contains("it is recorded"), "{stderr}");
        assert_eq!(the_only_record(&s.records).text, "the prompt\n");
    }

    #[test]
    fn a5_record_fails() {
        let s = setup(b"the prompt\n");
        fs::create_dir_all(s.records.parent().unwrap()).unwrap();
        fs::write(&s.records, b"a file where the directory should be").unwrap();
        let clipboard = MemClipboard::new();
        let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
        assert_eq!(report.code, 1);
        let stderr = report.stderr.unwrap();
        assert!(
            stderr.contains("is on the clipboard but was not recorded"),
            "{stderr}"
        );
        assert_eq!(clipboard.read().unwrap(), b"the prompt\n");
    }

    #[test]
    fn a5_neither() {
        let s = setup(b"the prompt\n");
        fs::create_dir_all(s.records.parent().unwrap()).unwrap();
        fs::write(&s.records, b"a file where the directory should be").unwrap();
        let clipboard = MemClipboard::failing_write();
        let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
        assert_eq!(report.code, 1);
        let stderr = report.stderr.unwrap();
        assert!(stderr.contains("did not arrive"), "{stderr}");
        assert!(stderr.contains("was not recorded"), "{stderr}");
    }

    #[test]
    fn refusals_touch_nothing() {
        let cases: &[(&[u8], &str)] = &[(b"", "is empty"), (b"ok \xff\xfe", "offset 3")];
        for (content, expected) in cases {
            let s = setup(content);
            let clipboard = MemClipboard::holding(b"sentinel");
            let report = run(s.file.as_os_str(), &s.context, &clipboard, &s.records);
            assert_eq!(report.code, 1);
            assert!(
                report.stderr.as_deref().unwrap().contains(expected),
                "{report:?}"
            );
            assert_eq!(clipboard.read().unwrap(), b"sentinel");
            assert!(!s.records.exists());
        }
    }
}
