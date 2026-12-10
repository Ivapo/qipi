---
title: main
sources:
  - src/main.rs
covers: >
  the command line (accepted forms, usage errors, help and version), the order of
  parsing, resolving and dispatch, exit codes, the list's terminal handling, and the
  stream's ends before its first line
max_lines: 45
generated: 2026-12-10
---

# Main

**Accepted forms** (`src/main.rs:parse`). The arguments are read as `OsString`.

| Form | Does |
|---|---|
| `qipi` | the list |
| `qipi copy <file>` | copy the file; `<file>` is anything except `-` |
| `qipi --follow` | the stream (`rules/follow.md`) |
| `qipi --help` or `-h` | print `src/main.rs:USAGE` to stdout, exit 0 |
| `qipi --version` or `-V` | print `qipi <version>`, exit 0 |

Anything else prints the usage to stderr and exits 2, with nothing on stdout. That
includes `copy` with no file, with `-` or with two files, `--follow` with anything after
it, and unknown commands and flags. Piped input is never read.

**Order** (`src/main.rs:run`)
1. Parse the arguments. `--help` and `--version` answer here, so they need no test
   variables.
2. Call `resolve` on the process environment and the build kind (`rules/targets.md`). A
   refusal exits 1.
3. Dispatch to `src/main.rs:copy_command`, `src/main.rs:list_command` or
   `src/main.rs:follow_command`. The process exits with the code they return.

**Copy** (`src/main.rs:copy_command`): build the context (an unreadable working directory
exits 1), open the clipboard (`src/main.rs:open_clipboard`), run `rules/copy.md`'s flow.

**List** (`src/main.rs:list_command`)
1. If stdin or stdout is not a terminal, exit 1 with a message and draw nothing.
2. Open the clipboard, run the check's first call (`rules/watch.md`), load the records.
   Records that cannot be read exit 1.
3. Build the list with that call's bytes, the time at opening and the local time.
4. `ratatui::init()` enters raw mode and installs a panic hook that restores the terminal;
   `ratatui::restore()` runs after the loop, whatever the result.

**Follow** (`src/main.rs:follow_command`). It needs no terminal.
1. Open the clipboard, run the check's first call (`rules/watch.md`), load the records.
   A failure exits 1 with one line on stderr, before anything reaches stdout.
2. Run `src/follow.rs:run` on stdout, locked, with the first call's bytes and the loaded
   records.
3. It ends with the reader gone, exit 0; or with a failure, one line on stderr and exit 1.

**Tests:** the argument table in `src/main.rs`; binary-level runs in `tests/`.
