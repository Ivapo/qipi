---
title: list
sources:
  - src/list.rs
covers: >
  the list's state, keys, mark, put-back, the live loop and the reload that keeps the
  selection
max_lines: 50
generated: 2026-12-10
---

# List

`src/list.rs:List` is built from the loaded records and the bytes the first check read.
The selection starts on the newest record; the mark is computed at once. Drawing is
`rules/list-draw.md`; setting up and restoring the terminal is `main`'s job.

**Keys** (`src/list.rs:on_key`). Only key presses count. These keys and no others:
- ↑ or k, ↓ or j: move the selection, which stops at either end; in the preview, scroll.
- Enter: put back the selected record (`src/list.rs:put_back`).
- p: open or close the preview, which reopens at the top.
- q, or Ctrl-C (which arrives as a key in raw mode): quit.
- Any other Ctrl chord, Esc and every other key: nothing.

**The mark.** After every press, `src/list.rs:refresh_mark` reads the clipboard and
`src/list.rs:apply_mark` marks each record by `src/list.rs:on_clipboard`, which the stream
shares: its text equals the bytes, byte for byte; no text marks nothing. Those bytes become
the bytes last read, which a reload marks against. Put back writes the text, reads it
back, compares, and reports in the status line; it writes no record.

**The loop** (`src/list.rs:run`, generic over Ratatui's backend). It takes its events
(`src/list.rs:Events`) and its two clocks (`src/list.rs:Clocks`) as parameters: crossterm
and the system's in `main`, scripted ones in tests. It draws once, then waits for an
event for at most the time left until the next check. After any event it draws. The
check falls due 500 ms after the last, on the monotonic clock, whatever arrived in
between; the wall clock only says what day it is. After a check it draws only when
`src/list.rs:apply` says so:
- the local date changed (`src/list.rs:set_now`), so rows switch between time and date;
- the first read after the change count moved: always;
- a second read: only when the mark it computes differs;
- the directory changed and the reload found something new (below).
A key's own read does not cancel a pending second read.

**Reload** (`src/list.rs:reload`), through `src/records.rs:load`, replaces the rows whole
and marks them against the bytes last read. It draws only when the file names, their
order or the skipped count differ, or a failure message appears, changes or goes.
- The selection follows its record by file name, and an open preview keeps its scroll.
- A record gone: the row now at its position, or the last row; the preview from its top.
- No rows left: the preview closes. Rows where there were none: the newest is selected.
- A reload that fails keeps the rows and says " the records could not be reloaded: …"
  in the status line until one succeeds.

**Measured** (release profile, 2026-12-10). 1,000 records of 16 KB: a reload after one
new record, with the mark and one draw, 16 to 33 ms; a clipboard change alone, the mark
and one draw, under 1 ms (PR8). Under a pseudo-terminal, a copy reached the open list
90 to 375 ms after it exited, mean 235 ms (PR6). An idle list used 13.4 ms of CPU in
30 s, debug binary (PR7).

**Tests:** A7, A8 (named pasteboard), A9's list cases and A10 in `src/list.rs`, with
PR5 and PR8 `#[ignore]`; A11, A16 and PR7's idle run in `tests/list.rs`.
