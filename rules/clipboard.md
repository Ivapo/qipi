---
title: clipboard
sources:
  - src/clipboard.rs
covers: >
  the clipboard interface, the NSPasteboard form of it, how the general pasteboard is
  guarded, and the in-memory form tests use
max_lines: 40
generated: 2026-12-10
---

# Clipboard

**Interface** (`src/clipboard.rs:Clipboard`). `write(bytes) -> bool` clears the clipboard
and sets the bytes; `read() -> Option<Vec<u8>>` returns its plain-text data;
`change_count() -> isize`, raised whenever any program replaces the contents, reads no
content. The copy flow, the list and the check take a `&dyn Clipboard`.

**NSPasteboard** (`src/clipboard.rs:MacPasteboard`), through `objc2-app-kit` 0.3:
- Write is `clearContents`, then `setData:forType:` with `NSPasteboardTypeString`
  (`public.utf8-plain-text`). Read is `dataForType:` with that type. The count is
  `changeCount`.
- Only the data calls are used, never the string calls, and no external tool is run, so
  the locale plays no part.
- Every call, the lazy open on first use (a `OnceCell`) included, runs inside its own
  `objc2::rc::autoreleasepool`, and read copies the bytes out before the pool drains.
  Without the pool, a process that reads after every copy keeps every text it read.
- `src/clipboard.rs:new` refuses a named target equal to `NSPasteboardNameGeneral` in
  every build, before anything is opened.

**The general pasteboard.** `src/clipboard.rs:general` is the only function in `src/` that
names the general-pasteboard accessor; in a debug-kind build, test code included, it
panics on its first line. `src/clipboard.rs:named` opens a pasteboard by name, checks
again that the name is not the general one, and asserts that the pasteboard which comes
back carries the name asked for. The count goes through the same opened pasteboard.

**For tests** (`src/clipboard.rs:MemClipboard`, `cfg(test)` only). It can start out
holding bytes, fail its write, or read back other bytes than were written. Its count
rises on each write and each clear. It can take bytes as another program's copy would
(`copied_by_other`), be cleared without data (`clear`), and get data with no rise
(`set_without_raise`), as a copy is between its two calls. It counts data reads and
change-count reads. A4, A5, A7, A9 and A10 use it.

**Measured**
- `NSPasteboard` works from any thread. A named pasteboard serves a process with no app
  bundle and keeps its content after the writer exits (OQ-2, A1). `releaseGlobally`
  empties a test pasteboard; `objc2-app-kit` 0.3.2 does not bind it, so tests call it
  through `msg_send!`.
- No pasteboard privacy alert on macOS 26.6.2, for the general pasteboard: at M1, and at
  M3 with the change count read twice a second while a list was open (2026-12-10).
