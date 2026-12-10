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

/// The list run as a child whose controlling terminal is a pseudo-terminal of a fixed
/// size, as the user's terminal would be (qp-001 gate A11). crossterm takes the size from
/// `/dev/tty`, so the pseudo-terminal must be the child's controlling terminal, not just
/// its stdout. A thread reads the master side throughout, because a first draw is larger
/// than the pseudo-terminal's buffer and the child would block writing it.
pub mod pty {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::Child;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use super::World;

    #[derive(Default)]
    struct Captured {
        bytes: Vec<u8>,
        /// The end offset of each chunk read, and when it arrived.
        chunks: Vec<(usize, Instant)>,
        closed: bool,
    }

    pub struct Screen {
        pub child: Child,
        master: File,
        captured: Arc<(Mutex<Captured>, Condvar)>,
    }

    impl Screen {
        /// Opens `qipi` in `world` on a `columns`×`rows` pseudo-terminal.
        pub fn open(world: &World, columns: u16, rows: u16) -> Screen {
            let (mut master, mut slave) = (0, 0);
            let mut size = libc::winsize {
                ws_row: rows,
                ws_col: columns,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: openpty writes the two descriptors; no name or termios is asked for.
            let opened = unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut size,
                )
            };
            assert_eq!(opened, 0, "openpty: {}", std::io::Error::last_os_error());
            // Neither descriptor leaks into other children the tests spawn meanwhile, which
            // would keep the slave side open.
            for fd in [master, slave] {
                // SAFETY: plain descriptor flag change on descriptors this test owns.
                assert_eq!(
                    unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
                    0
                );
            }

            let mut command = world.qipi();
            command.env("TERM", "xterm-256color");
            // SAFETY: login_tty only makes a session, sets the controlling terminal and
            // duplicates the descriptor onto 0, 1 and 2; std runs this after its own stdio
            // setup, so the pseudo-terminal wins.
            unsafe {
                command.pre_exec(move || {
                    if libc::login_tty(slave) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let child = command.spawn().unwrap();
            // SAFETY: the parent's copy of the slave is no longer needed.
            unsafe { libc::close(slave) };
            // SAFETY: `master` is an open descriptor that nothing else owns.
            let master = unsafe { File::from_raw_fd(master) };

            let captured: Arc<(Mutex<Captured>, Condvar)> = Arc::default();
            let mut reader = master.try_clone().unwrap();
            let shared = Arc::clone(&captured);
            std::thread::spawn(move || {
                let mut chunk = vec![0; 1 << 16];
                loop {
                    let read = reader.read(&mut chunk);
                    let (lock, ready) = &*shared;
                    let mut captured = lock.lock().unwrap();
                    match read {
                        Ok(n) if n > 0 => {
                            captured.bytes.extend_from_slice(&chunk[..n]);
                            let end = captured.bytes.len();
                            captured.chunks.push((end, Instant::now()));
                            ready.notify_all();
                        }
                        // EOF, or EIO once the child's side is gone.
                        _ => {
                            captured.closed = true;
                            ready.notify_all();
                            return;
                        }
                    }
                }
            });
            Screen {
                child,
                master,
                captured,
            }
        }

        /// How many bytes the child has written so far.
        pub fn len(&self) -> usize {
            self.captured.0.lock().unwrap().bytes.len()
        }

        /// Waits until `needle` appears in the output written from offset `from` on.
        /// Returns the offset just past it and when the chunk holding its last byte
        /// arrived, or `None` at the deadline.
        pub fn wait_for(
            &self,
            from: usize,
            needle: &[u8],
            timeout: Duration,
        ) -> Option<(usize, Instant)> {
            let deadline = Instant::now() + timeout;
            let (lock, ready) = &*self.captured;
            let mut captured = lock.lock().unwrap();
            loop {
                let found = captured.bytes[from.min(captured.bytes.len())..]
                    .windows(needle.len())
                    .position(|window| window == needle);
                if let Some(at) = found {
                    let end = from + at + needle.len();
                    let arrived = captured
                        .chunks
                        .iter()
                        .find(|(chunk_end, _)| *chunk_end >= end)
                        .map(|(_, arrived)| *arrived)
                        .unwrap();
                    return Some((end, arrived));
                }
                let now = Instant::now();
                if now >= deadline || captured.closed {
                    return None;
                }
                captured = ready.wait_timeout(captured, deadline - now).unwrap().0;
            }
        }

        /// The output written from offset `from` on.
        pub fn output_from(&self, from: usize) -> Vec<u8> {
            let captured = self.captured.0.lock().unwrap();
            captured.bytes[from.min(captured.bytes.len())..].to_vec()
        }

        /// Types into the terminal.
        pub fn keys(&mut self, bytes: &[u8]) {
            self.master.write_all(bytes).unwrap();
            self.master.flush().unwrap();
        }

        /// The child's exit code, waiting at most `timeout`; `None` if it still runs.
        pub fn exit_code(&mut self, timeout: Duration) -> Option<i32> {
            let deadline = Instant::now() + timeout;
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status.code();
                }
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// The child's resident size in KB, from `ps -o rss=`.
        pub fn rss_kb(&self) -> u64 {
            let output = std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &self.child.id().to_string()])
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse()
                .unwrap()
        }

        /// The child's user and system CPU time, from `proc_pid_rusage`, which reports it
        /// in Mach time units, converted with the Mach timebase. libc marks the timebase
        /// deprecated in favour of another crate; it is still the system's call.
        #[allow(deprecated)]
        pub fn cpu_time(&self) -> Duration {
            let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
            // SAFETY: the buffer is a `rusage_info_v2`, the flavor asked for.
            let result = unsafe {
                libc::proc_pid_rusage(
                    self.child.id() as libc::c_int,
                    libc::RUSAGE_INFO_V2,
                    (&mut info as *mut libc::rusage_info_v2).cast(),
                )
            };
            assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
            let mut timebase = libc::mach_timebase_info { numer: 0, denom: 0 };
            // SAFETY: writes only into `timebase`.
            let result = unsafe { libc::mach_timebase_info(&mut timebase) };
            assert_eq!(result, 0);
            let ticks = u128::from(info.ri_user_time + info.ri_system_time);
            let nanos = ticks * u128::from(timebase.numer) / u128::from(timebase.denom);
            Duration::from_nanos(nanos as u64)
        }

        /// The child's CPU time as `ps -o time=` prints it, a cross-check of `cpu_time`.
        pub fn ps_time(&self) -> String {
            let output = std::process::Command::new("ps")
                .args(["-o", "time=", "-p", &self.child.id().to_string()])
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            if self.child.try_wait().ok().flatten().is_none() {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }
}
