---
title: follow
sources:
  - src/follow.rs
  - src/main.rs
covers: >
  the stream's contract for a consumer: the probe and the version it starts at, the form,
  the header, the line and its rows, what a line leaves out, quietness, the keepalive and
  the three ends
max_lines: 60
generated: 2026-12-10
---

# Follow

`qipi --follow` writes the records and the mark to stdout as newline-delimited JSON, for
another program to draw (qp-001 §2.12). It is show-only: nothing in it puts a record back.
It needs no terminal, never touches one and never reads stdin.

**The probe.** Run `qipi --version` first: it prints `qipi X.Y.Z`, and answers before
`resolve`, so it touches nothing. The stream exists from 0.3.0, versions compared as
numbers. An older qipi answers `--follow` with its usage on stderr, exit 2 and nothing on
stdout, which also means "no stream" whatever the version said.

**The form** (`src/main.rs:parse`): `qipi --follow` alone; anything after it exits 2.
Targets resolve as for every command (`rules/targets.md`). Before the first line,
`src/main.rs:follow_command` opens the clipboard, runs the check's first call
(`rules/watch.md`) and loads the records.

**The header**, once and first (`src/follow.rs:header`): `{"qipi":"<version>","schema":1}`.
A key added later keeps `src/follow.rs:SCHEMA`; a key removed or changed raises it.

**A line** (`src/follow.rs:line`) is one snapshot that replaces the last:
`{"rows":[…],"total":N}`. `rows` holds the newest `src/follow.rs:ROWS` (50) records,
newest first; `total` counts every record loaded. No records, or no directory yet, is
`{"rows":[],"total":0}`. Each row has these keys, in this order, and no others:

| Key | Value |
|---|---|
| `copied_at` | UTC, RFC 3339 with six fraction digits (`src/records.rs:COPIED_AT`) |
| `cwd`, `file` | as stored, whole |
| `id` | the record's file name without `.json`: unique and stable |
| `on_clipboard` | the mark: the text equals the clipboard's bytes (`src/list.rs:on_clipboard`) |

**Left out:** the text, so every ⌘C does not resend up to fifty prompts into another
program's memory and logs; the session id, which only the preview shows; and drawn
values. The consumer formats the time, redraws "today" at local midnight itself, and
replaces control characters: JSON escapes the C0 controls but not DEL, C1 or U+2028.

**The loop** (`src/follow.rs:run`) keeps only the records last loaded, the clipboard's
last bytes (or none), the last line written and the time of the last write. It writes
the header and the first line, then sleeps, with no thread, until the earlier of the next
check (every `src/watch.rs:PERIOD`, 500 ms) and the keepalive: a bare newline
`src/follow.rs:KEEPALIVE` (5 s) after the last write. A check that read the clipboard or
saw the directory change rebuilds the line, reloading for the latter, and writes it
**only if it differs** from the last: a ⌘C of text no record holds, when none was
marked, writes nothing.

**Three ends.** stdout carries the header, snapshots and blank lines only. stderr is
empty until the end, and then holds at most one line, prefixed `qipi: `.
1. The reader goes away: the next write fails with a broken pipe (Rust ignores
   `SIGPIPE`), and the process exits 0 within 5 s (`src/follow.rs:send`).
2. A failure mid-stream: a reload that fails, or a write that fails other than with a
   broken pipe. One line on stderr, exit 1.
3. A failure before the first line: a refusal, a pasteboard that will not open,
   unreadable records. One line on stderr, exit 1, stdout empty.

**Measured** (2026-12-10): with 1,000 records of 16 KB, a first line of 13,972 bytes in
18 to 101 ms (PR9). A copy reached the stream 495 ms after it exited (PR10). Idle for
60 s: 12 blank lines, no JSON line, 20 ms of CPU, debug binary (PR11).

**Tests:** A12, PR9 in `src/follow.rs`; A13 to A15, PR11 in `tests/follow.rs`; ignored: PR9, A15, PR11.
