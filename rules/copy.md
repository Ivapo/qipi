---
title: copy
sources:
  - src/copy.rs
covers: >
  the qipi copy flow: what a file must be, the order of write, check and record, and the
  exit code and message for each outcome
max_lines: 40
generated: 2026-12-05
---

# Copy

`src/copy.rs:run` takes the argument, a `src/copy.rs:Context`, a `&dyn Clipboard` and
the records directory. It returns a `src/copy.rs:Report` holding the exit code and the
lines to print, so every outcome can be tested without starting a process. `main` fills
in the context:
- `cwd`, from `current_dir`, which gives the resolved path;
- `session_id`, from `CLAUDE_CODE_SESSION_ID` when that is non-empty;
- the time, as UTC;
- the process id.

**File checks** (`src/copy.rs:check`), in this order:
1. The metadata, with symlinks followed, must show a regular file.
2. The file must be readable.
3. It must not be empty.
4. It must be valid UTF-8; the message gives the offset of the first invalid byte.

Any failure exits 1 and touches neither the clipboard nor the records. Otherwise the bytes
are kept exactly as they are.

**Then:**
1. Write the clipboard and read it back. The text *arrived* when the write succeeded and
   the read-back equals the bytes.
2. Write the record whether or not the text arrived. `file` is the argument when it is
   absolute, otherwise `cwd` joined with it; symlinks are not resolved.

**Outcomes.** Every message after the first goes to stderr, starting with `qipi: `.

| arrived | recorded | exit | message |
|---|---|---|---|
| yes | yes | 0 | one stdout line: the path and byte count, "on the clipboard, checked, and recorded" |
| no | yes | 1 | "did not arrive …, but it is recorded", giving whether the write was refused or different bytes came back |
| yes | no | 1 | "the text is on the clipboard but was not recorded: <error>" |
| no | no | 1 | "did not arrive … and was not recorded: <error>" |

qipi does not retry, and does not restore what was on the clipboard before.

**Tests:** A4, A5 and the refusals in `src/copy.rs`, with `MemClipboard`. A1, A2, A3 and
A5 run at binary level in `tests/copy.rs`.
