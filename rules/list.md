---
title: list
sources:
  - src/list.rs
covers: >
  the list's state, keys, mark, put-back, drawing (rows, preview, footer), the
  placeholders for control characters, and local time
max_lines: 50
generated: 2026-12-05
---

# List

`src/list.rs:List` is built from the loaded records. The selection starts on the newest
record, and the mark is computed as the list is built. `src/list.rs:run` draws, reads one
key, and repeats until `src/list.rs:on_key` returns `Quit`. Setting up and restoring the
terminal is `main`'s job.

**Keys** (`src/list.rs:on_key`). Only key presses count. These keys and no others:
- ↑ or k, ↓ or j: move the selection, which stops at either end. In the preview they
  scroll instead.
- Enter: put back the selected record (`src/list.rs:put_back`).
- p: open or close the preview, which reopens at the top.
- q, or Ctrl-C (which arrives as a key in raw mode): quit.
- Any other Ctrl chord, Esc and every other key: nothing.

**After every press**, `src/list.rs:refresh_mark` reads the clipboard once and marks each
record whose text equals it byte for byte. There is no timer. Put back writes the text,
reads it back, compares, and reports in the status line; it writes no record.

**Rows** (`src/list.rs:draw_table`)
- Each row shows the last component of `cwd`, the file name, the time and
  `● on clipboard`.
- Column widths follow the longest entry, capped at 32 for `cwd`, 48 for the file name
  and 10 for the time.
- The selected row is bold, after ` > `. With no records, the body says so.
- The time is `HH:MM` when the local date is today, otherwise `YYYY-MM-DD`
  (`src/list.rs:short_time`). "Today" is fixed when the list opens.

**Footer:** the status, a count of unreadable records if any, the key help.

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

**Local time:** `src/list.rs:system_local` (`localtime_r`, else UTC); tests pass UTC.

**Measured:** loading 1,000 records of 4,096 bytes, marking them and drawing once took
35.4 ms on the first run, in the release profile (PR5, 2026-12-05).

**Tests:** A7, A8 (on a named pasteboard) and PR5 (`#[ignore]`) in `src/list.rs`.
