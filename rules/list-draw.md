---
title: list-draw
sources:
  - src/list.rs
covers: >
  how the list is drawn: rows, footer, preview, the placeholders for control characters,
  and local time
max_lines: 40
generated: 2026-12-10
---

# List drawing

`src/list.rs:draw` lays out the body, a status line and the key help. It writes to
whatever Ratatui backend the loop was given (`rules/list.md`).

**Rows** (`src/list.rs:draw_table`)
- Each row shows the last component of `cwd`, the file name, the time and
  `● on clipboard`.
- Column widths follow the longest entry, capped at 32 for `cwd`, 48 for the file name
  and 10 for the time.
- The selected row is bold, after ` > `. With no records, the body says so.

**Time** (`src/list.rs:short_time`): `HH:MM` when the local date is today, otherwise
`YYYY-MM-DD`. "Today" is the wall-clock time last taken, which each check takes again, so
it moves past midnight. The preview shows the full local date and time. Local time is
`src/list.rs:system_local` (`localtime_r`, else UTC); tests pass UTC.

**Footer:** the status (put-back's result), a failed reload's message, a count of
unreadable records if any, then the key help, dimmed.

**Preview** (`src/list.rs:preview_lines`): directory, file, time, session (or "none"), a
blank line, the text. Lines hard-wrap to the last drawn width (`src/list.rs:wrap`); the
scroll stops at the last screenful.

**Placeholders**
- A C0 control becomes U+2400 plus its code, DEL becomes U+2421, and any other
  `char::is_control` character becomes U+FFFD (`src/list.rs:picture`).
- `src/list.rs:sanitize_name` applies this to names and header fields, tab and newline
  included.
- `src/list.rs:preview_text` applies it to the text, except that a newline breaks the line
  and a tab becomes spaces up to the next multiple of 8 columns (unicode-width). A CRLF
  text therefore shows `␍` at each line end.

**Measured:** loading 1,000 records of 4,096 bytes, marking them and drawing once took
35.4 ms on the first run in the release profile (PR5, 2026-12-05); 28.1 ms when re-run
on 2026-12-10.

**Tests:** A7 in `src/list.rs`, and PR5 (`#[ignore]`).
