//! qipi: keeps the prompts copied through it, so one lost from the macOS clipboard can be
//! put back (qp-001).

mod clipboard;
mod copy;
mod follow;
mod list;
mod records;
mod targets;
mod watch;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};

use time::OffsetDateTime;

use crate::clipboard::MacPasteboard;
use crate::list::{Clock, List, SystemClocks, TerminalEvents};
use crate::targets::{BuildKind, Targets};
use crate::watch::Watch;

const USAGE: &str = "\
usage: qipi               list what was copied; Enter puts one back on the clipboard
       qipi copy <file>   put a UTF-8 text file on the clipboard, check it, record it
       qipi --follow      stream the records and the mark as JSON lines, for another program
       qipi --help | --version";

enum Command {
    List,
    Copy(OsString),
    Follow,
    Help,
    Version,
}

/// Anything but these is a usage error: `copy` with no file, with `-`, or with two, and
/// `--follow` with anything after it.
fn parse(args: &[OsString]) -> Option<Command> {
    match args {
        [] => Some(Command::List),
        [flag] if flag == "--help" || flag == "-h" => Some(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Some(Command::Version),
        [flag] if flag == "--follow" => Some(Command::Follow),
        [command, file] if command == "copy" && file != "-" => Some(Command::Copy(file.clone())),
        _ => None,
    }
}

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    // Arguments first, so a usage error exits 2 before anything else runs.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some(command) = parse(&args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    match command {
        Command::Help => {
            println!("{USAGE}");
            return 0;
        }
        Command::Version => {
            println!("qipi {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Command::List | Command::Copy(_) | Command::Follow => {}
    }

    let env: HashMap<OsString, OsString> = std::env::vars_os().collect();
    let targets = match targets::resolve(&env, BuildKind::current()) {
        Ok(targets) => targets,
        Err(refusal) => {
            eprintln!("qipi: {refusal}");
            return 1;
        }
    };

    match command {
        Command::Copy(file) => copy_command(&file, &targets, &env),
        Command::Follow => follow_command(&targets),
        _ => list_command(&targets),
    }
}

fn open_clipboard(targets: &Targets) -> Result<MacPasteboard, i32> {
    MacPasteboard::new(&targets.pasteboard).map_err(|message| {
        eprintln!("qipi: {message}");
        1
    })
}

fn copy_command(file: &OsStr, targets: &Targets, env: &HashMap<OsString, OsString>) -> i32 {
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            eprintln!("qipi: cannot read the working directory: {error}");
            return 1;
        }
    };
    let session_id = env
        .get(OsStr::new("CLAUDE_CODE_SESSION_ID"))
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty());
    let context = copy::Context {
        cwd,
        session_id,
        now: OffsetDateTime::now_utc(),
        pid: std::process::id(),
    };
    let clipboard = match open_clipboard(targets) {
        Ok(clipboard) => clipboard,
        Err(code) => return code,
    };
    let report = copy::run(file, &context, &clipboard, &targets.records_dir);
    if let Some(line) = report.stdout {
        println!("{line}");
    }
    if let Some(line) = report.stderr {
        eprintln!("{line}");
    }
    report.code
}

fn list_command(targets: &Targets) -> i32 {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("qipi: the list needs a terminal on stdin and stdout");
        return 1;
    }
    let clipboard = match open_clipboard(targets) {
        Ok(clipboard) => clipboard,
        Err(code) => return code,
    };
    // The opening load and mark are the check's first call: it reads the change count and
    // the directory's state before the data and the records, so nothing lands unseen
    // between opening and watching (qp-001 §2.11).
    let mut watch = Watch::new(&targets.records_dir);
    let first = watch.check(&clipboard);
    let loaded = match records::load(&targets.records_dir) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!(
                "qipi: cannot read the records in {}: {error}",
                targets.records_dir.display()
            );
            return 1;
        }
    };
    let clock = Clock {
        now: OffsetDateTime::now_utc(),
        to_local: list::system_local,
    };
    let mut list = List::new(loaded, clock, first.clipboard.bytes());

    // `init` installs a panic hook that restores the terminal before the panic prints.
    let mut terminal = ratatui::init();
    let result = list::run(
        &mut terminal,
        &mut list,
        &clipboard,
        &mut watch,
        &targets.records_dir,
        &TerminalEvents,
        &SystemClocks,
    );
    ratatui::restore();
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("qipi: {error}");
            1
        }
    }
}

/// `qipi --follow` (qp-001 §2.12). Everything that can fail before the first line fails
/// here, with one line on stderr and nothing on stdout: the clipboard that will not open,
/// and the first load. The header goes out only after both succeed.
fn follow_command(targets: &Targets) -> i32 {
    let clipboard = match open_clipboard(targets) {
        Ok(clipboard) => clipboard,
        Err(code) => return code,
    };
    // As for the list: the first load and mark are the check's first call (qp-001 §2.11).
    let mut watch = Watch::new(&targets.records_dir);
    let first = watch.check(&clipboard);
    let loaded = match records::load(&targets.records_dir) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!(
                "qipi: cannot read the records in {}: {error}",
                targets.records_dir.display()
            );
            return 1;
        }
    };
    let state = follow::State {
        records: loaded.records,
        clipboard: first.clipboard.bytes().map(<[u8]>::to_vec),
    };
    let end = follow::run(
        &mut io::stdout().lock(),
        &clipboard,
        &mut watch,
        &targets.records_dir,
        state,
    );
    match end {
        follow::End::ReaderGone => 0,
        follow::End::Failed(message) => {
            eprintln!("qipi: {message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<&'static str> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args).map(|command| match command {
            Command::List => "list",
            Command::Copy(_) => "copy",
            Command::Follow => "follow",
            Command::Help => "help",
            Command::Version => "version",
        })
    }

    #[test]
    fn arguments() {
        assert_eq!(parsed(&[]), Some("list"));
        assert_eq!(parsed(&["copy", "notes/a.txt"]), Some("copy"));
        assert_eq!(parsed(&["--help"]), Some("help"));
        assert_eq!(parsed(&["-V"]), Some("version"));
        assert_eq!(parsed(&["--follow"]), Some("follow"));
        for usage_error in [
            &["copy"][..],
            &["copy", "-"],
            &["copy", "a.txt", "b.txt"],
            &["list"],
            &["--follow", "extra"],
            &["--follow", "--follow"],
            &["follow"],
            &["copy", "--help", "x"],
        ] {
            assert_eq!(parsed(usage_error), None, "{usage_error:?}");
        }
    }
}
