---
title: watch
sources:
  - src/watch.rs
covers: >
  the check that keeps a live list current: what it reads and stores, when it reads the
  clipboard's data, the second read, and what it returns
max_lines: 30
generated: 2026-12-10
---

# Watch

`src/watch.rs:Watch` is the check of qp-001 §2.11. It knows nothing of the terminal, the
list or "today", never sleeps or blocks, and holds no timer: the caller runs it, every
`src/watch.rs:PERIOD` (500 ms), and decides what a failure means.

**It starts with nothing seen** (`src/watch.rs:new`), so its first call finds both the
clipboard and the records directory changed. The caller's opening load and mark come
from that call.

**One call** (`src/watch.rs:check`), in this order:
1. Read the clipboard's change count and `stat` the records directory, following
   symlinks: absent, the entry's file type and modification time, or the error kind and
   code (`src/watch.rs:DirState`). Store both before reading anything else, so a change
   that lands after this moment differs at the next call.
2. If the count moved, read the clipboard's data. If that read found no text, arm one
   more read: a copy is a clear, which raises the count, then a set, which does not.
3. If the count did not move and a read is armed, read once more and disarm; that read
   never arms a third, so no text costs one extra read. Otherwise nothing is read.

**It returns** `src/watch.rs:Changes`: the clipboard as one of `src/watch.rs:Data`
(`Unread`; `NoText`, read and holding no text; `Bytes`), whether that was the second
read, and whether the directory's state differs from the last one seen. A temporary
file arriving is a change like any other; telling it apart is the caller's reload.

**Measured** (2026-12-10, release profile, named pasteboard, 1,000 records): a check that
finds nothing changed takes 2.1 µs on average over 1,000 checks (PR7).

**Tests:** A9's check-level cases in `src/watch.rs`, PR7 per check (`#[ignore]`).
