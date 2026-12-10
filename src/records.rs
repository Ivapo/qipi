//! Records: one JSON file per `qipi copy`, kept forever (qp-001 §2.5).

use std::ffi::OsStr;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::format_description::BorrowedFormatItem;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{OffsetDateTime, UtcOffset};

use crate::targets;

pub const VERSION: u32 = 1;

/// RFC 3339 in UTC, always with a six-digit fraction.
pub(crate) const COPIED_AT: &[BorrowedFormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]Z");
/// The same instant, as a file name.
const FILE_STAMP: &[BorrowedFormatItem<'static>] =
    format_description!("[year][month][day]T[hour][minute][second].[subsecond digits:6]Z");

/// The file's shape. Field order is the order written.
#[derive(Serialize, Deserialize)]
struct RecordFile {
    version: u32,
    copied_at: String,
    cwd: String,
    session_id: Option<String>,
    file: String,
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub copied_at: OffsetDateTime,
    pub cwd: String,
    pub session_id: Option<String>,
    pub file: String,
    pub text: String,
}

/// A loaded record and the name of its file, `.json` included. The name is the record's
/// identity: unique by how it is made, and it never changes (qp-001 §2.11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub record: Record,
}

/// What `load` found: the records newest first, each with its file name, and how many
/// files could not be read.
#[derive(Debug, Default)]
pub struct Loaded {
    pub records: Vec<Named>,
    pub skipped: usize,
}

/// The record-write guard's predicate: true when a debug-kind build must not write
/// records into `dir`, given the process's `HOME`. That is when `HOME` is unset, empty or
/// relative, or when `dir` is or lies under the default directory, compared as `resolve`
/// compares. A relative `dir` or one with a `..` component cannot be compared, so it is
/// refused too.
pub fn forbidden_dir(dir: &Path, home: Option<&OsStr>) -> bool {
    let Ok(default) = targets::default_dir(home) else {
        return true;
    };
    !dir.is_absolute() || targets::has_parent_component(dir) || targets::is_or_under(dir, &default)
}

/// Writes one record into `dir` and returns its path. The directory is made 0700 and the
/// file 0600, set explicitly rather than left to the umask. The file is written under a
/// temporary name and renamed, so a reader never sees half a record.
pub fn write(dir: &Path, record: &Record, pid: u32) -> io::Result<PathBuf> {
    if cfg!(any(test, debug_assertions)) && forbidden_dir(dir, std::env::var_os("HOME").as_deref())
    {
        panic!(
            "qipi: a debug-kind build does not write records into {}",
            dir.display()
        );
    }

    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))?;

    let utc = record.copied_at.to_offset(UtcOffset::UTC);
    let format = |items| utc.format(items).map_err(io::Error::other);
    let name = format!("{}-{pid}.json", format(FILE_STAMP)?);
    let body = RecordFile {
        version: VERSION,
        copied_at: format(COPIED_AT)?,
        cwd: record.cwd.clone(),
        session_id: record.session_id.clone(),
        file: record.file.clone(),
        text: record.text.clone(),
    };
    let mut json = serde_json::to_vec_pretty(&body).map_err(io::Error::other)?;
    json.push(b'\n');

    let temporary = dir.join(format!(".tmp-{name}"));
    let path = dir.join(&name);
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(&json)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(path)
}

fn parse(bytes: &[u8]) -> Option<Record> {
    let file: RecordFile = serde_json::from_slice(bytes).ok()?;
    if file.version != VERSION {
        return None;
    }
    let copied_at = OffsetDateTime::parse(&file.copied_at, &Rfc3339).ok()?;
    Some(Record {
        copied_at,
        cwd: file.cwd,
        session_id: file.session_id,
        file: file.file,
        text: file.text,
    })
}

/// Reads every record in `dir`, newest first. A missing directory holds no records.
/// Temporary files are ignored; a record that cannot be parsed is counted in `skipped`.
pub fn load(dir: &Path) -> io::Result<Loaded> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Loaded::default()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    let mut skipped = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.') || !name.ends_with(".json") {
            continue;
        }
        match fs::read(entry.path()).ok().as_deref().and_then(parse) {
            Some(record) => found.push((name.to_owned(), record)),
            None => skipped += 1,
        }
    }
    found.sort_by(|(a_name, a), (b_name, b)| {
        b.copied_at
            .cmp(&a.copied_at)
            .then_with(|| b_name.cmp(a_name))
    });
    Ok(Loaded {
        records: found
            .into_iter()
            .map(|(name, record)| Named { name, record })
            .collect(),
        skipped,
    })
}

#[cfg(test)]
pub fn sample(text: &str, cwd: &str, file: &str, copied_at: OffsetDateTime) -> Record {
    Record {
        copied_at,
        cwd: cwd.to_owned(),
        session_id: None,
        file: file.to_owned(),
        text: text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a6_record_guard_table() {
        let home = Some(OsStr::new("/Users/someone"));
        let cases: &[(&str, Option<&OsStr>, bool)] = &[
            // Elsewhere: allowed.
            ("/private/var/folders/xy/T/qipi/records", home, false),
            (
                "/Users/someone/Library/Application Support/qipi-other/records",
                home,
                false,
            ),
            ("/Users/someone/elsewhere/records", home, false),
            // The default directory, or under it, in any case: forbidden.
            (
                "/Users/someone/Library/Application Support/qipi",
                home,
                true,
            ),
            (
                "/Users/someone/Library/Application Support/qipi/records",
                home,
                true,
            ),
            (
                "/USERS/someone/library/Application Support/QIPI/records",
                home,
                true,
            ),
            // Not comparable: forbidden.
            ("records", home, true),
            (
                "/tmp/../Users/someone/Library/Application Support/qipi/records",
                home,
                true,
            ),
            // HOME unset, empty, relative: forbidden.
            ("/private/var/folders/xy/T/qipi/records", None, true),
            (
                "/private/var/folders/xy/T/qipi/records",
                Some(OsStr::new("")),
                true,
            ),
            (
                "/private/var/folders/xy/T/qipi/records",
                Some(OsStr::new("someone")),
                true,
            ),
        ];
        for (dir, home, expected) in cases {
            assert_eq!(
                forbidden_dir(Path::new(dir), *home),
                *expected,
                "{dir} with HOME {home:?}"
            );
        }
    }

    #[test]
    fn write_then_load_round_trips_and_orders_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let records = dir.path().join("records");
        let older = sample(
            "older\n",
            "/w/a",
            "/w/a/one.txt",
            datetime!(2026-12-04 09:00:00.25 UTC),
        );
        let mut newer = sample(
            "new\u{0}er\r\n",
            "/w/b",
            "/w/b/two.txt",
            datetime!(2026-12-05 15:40:12.123456 UTC),
        );
        newer.session_id = Some("session-b".to_owned());
        write(&records, &older, 10).unwrap();
        let path = write(&records, &newer, 11).unwrap();
        assert_eq!(path.file_name().unwrap(), "20261205T154012.123456Z-11.json");
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["copied_at"], "2026-12-05T15:40:12.123456Z");
        assert_eq!(json["version"], 1);

        fs::write(records.join("broken.json"), b"{ not json").unwrap();
        fs::write(records.join(".tmp-ignored.json"), b"{ half").unwrap();
        fs::write(records.join("notes.txt"), b"not a record").unwrap();

        let loaded = load(&records).unwrap();
        let records: Vec<&Record> = loaded.records.iter().map(|named| &named.record).collect();
        assert_eq!(records, vec![&newer, &older]);
        assert_eq!(loaded.records[0].name, "20261205T154012.123456Z-11.json");
        assert_eq!(loaded.skipped, 1);
    }

    #[test]
    fn a_missing_directory_holds_no_records() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(&dir.path().join("records")).unwrap();
        assert!(loaded.records.is_empty());
        assert_eq!(loaded.skipped, 0);
    }
}
