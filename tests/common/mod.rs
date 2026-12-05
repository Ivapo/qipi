//! What the binary-level tests share: a uniquely named test pasteboard read with the tests'
//! own AppKit code, temporary directories, and a `qipi` command with a controlled
//! environment. Nothing here names the user's clipboard.

#![allow(dead_code)]

#[cfg(not(debug_assertions))]
compile_error!("the integration tests run the qipi binary and need debug assertions on");

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};

pub const PREFIX: &str = "qipi-test-";

/// A pasteboard named `qipi-test-<tag>-<pid>-<nanos>`, released when dropped, so a failed
/// assertion still releases it.
pub struct TestPasteboard {
    pub name: String,
}

impl TestPasteboard {
    pub fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("{PREFIX}{tag}-{}-{nanos}", std::process::id());
        assert!(name.starts_with(PREFIX));
        TestPasteboard { name }
    }

    fn handle(&self) -> Retained<NSPasteboard> {
        assert!(self.name.starts_with(PREFIX));
        let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(&self.name));
        assert_eq!(pasteboard.name().to_string(), self.name);
        pasteboard
    }

    /// The plain-text data, read with this test's own code rather than qipi's.
    pub fn read(&self) -> Option<Vec<u8>> {
        self.handle()
            .dataForType(unsafe { NSPasteboardTypeString })
            .map(|data| data.to_vec())
    }

    /// Puts a sentinel there, to show later that a refused run left it alone.
    pub fn put(&self, bytes: &[u8]) {
        let pasteboard = self.handle();
        pasteboard.clearContents();
        let data = NSData::with_bytes(bytes);
        assert!(pasteboard.setData_forType(Some(&data), unsafe { NSPasteboardTypeString }));
    }
}

impl Drop for TestPasteboard {
    fn drop(&mut self) {
        let pasteboard = self.handle();
        // objc2-app-kit 0.3.2 does not bind this method.
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
    }
}

/// One test's world: a test pasteboard and, under one temporary directory, a stand-in
/// `HOME`, the `QIPI_HOME`, and a working directory.
pub struct World {
    pub pasteboard: TestPasteboard,
    _root: tempfile::TempDir,
    pub home: PathBuf,
    pub qipi_home: PathBuf,
    pub work: PathBuf,
}

impl World {
    pub fn new(tag: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let qipi_home = root.path().join("qipi-home");
        let work = root.path().join("work");
        for dir in [&home, &qipi_home, &work] {
            std::fs::create_dir(dir).unwrap();
        }
        World {
            pasteboard: TestPasteboard::new(tag),
            _root: root,
            home,
            qipi_home,
            work,
        }
    }

    pub fn records_dir(&self) -> PathBuf {
        self.qipi_home.join("records")
    }

    /// Every file in the records directory, temporary ones included. None when the
    /// directory does not exist.
    pub fn record_files(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.records_dir()) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
        files.sort();
        files
    }

    /// The environment every run gets: nothing inherited, so no locale variable and no
    /// session id, a stand-in `HOME`, and both test variables.
    pub fn configure(&self, command: &mut Command) {
        command
            .env_clear()
            .env_remove("LANG")
            .env_remove("LC_ALL")
            .env_remove("LC_CTYPE")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("HOME", &self.home)
            .env("QIPI_PASTEBOARD", &self.pasteboard.name)
            .env("QIPI_HOME", &self.qipi_home)
            .current_dir(&self.work)
            .stdin(Stdio::null());
    }

    pub fn qipi(&self) -> Command {
        let mut command = Command::new(qipi_binary());
        self.configure(&mut command);
        command
    }
}

pub fn qipi_binary() -> &'static str {
    env!("CARGO_BIN_EXE_qipi")
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}
