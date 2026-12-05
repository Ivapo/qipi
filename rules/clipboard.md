---
title: clipboard
sources:
  - src/clipboard.rs
covers: >
  the clipboard interface, the NSPasteboard form of it, how the general pasteboard is
  guarded, and the in-memory form tests use
max_lines: 40
generated: 2026-12-05
---

# Clipboard

**Interface** (`src/clipboard.rs:Clipboard`). `write(bytes) -> bool` clears the clipboard
and sets the bytes. `read() -> Option<Vec<u8>>` returns its plain-text data. The copy flow
and the list take a `&dyn Clipboard`, never a concrete type.

**NSPasteboard** (`src/clipboard.rs:MacPasteboard`), through `objc2-app-kit` 0.3:
- Write is `clearContents`, then `setData:forType:` with `NSPasteboardTypeString`
  (`public.utf8-plain-text`).
- Read is `dataForType:` with the same type.
- Only the data calls are used, never the string calls, and no external tool is run, so
  the locale plays no part.
- The pasteboard is opened on first use, through a `OnceCell`. `src/clipboard.rs:new`
  refuses a named target equal to `NSPasteboardNameGeneral` in every build, before
  anything is opened.

**The general pasteboard.** `src/clipboard.rs:general` is the only function in `src/` that
names the general-pasteboard accessor. In a debug-kind build, test code included, it
panics on its first line. `src/clipboard.rs:named` opens a pasteboard by name. It checks
again that the name is not the general one, and asserts that the pasteboard which comes
back carries the name asked for.

**For tests.** `src/clipboard.rs:MemClipboard` is compiled only under `cfg(test)`. It can
start out holding bytes, fail its write, or read back other bytes than were written. The
unit tests for A4, A5 and A7 use it.

**Measured**
- `NSPasteboard` works from any thread. A named pasteboard serves a process with no app
  bundle, and keeps its content after the writer exits (OQ-2 and A1). `releaseGlobally`
  empties a test pasteboard; `objc2-app-kit` 0.3.2 does not bind it, so tests call it
  through `msg_send!`.
- On macOS 26.6.2 no pasteboard privacy alert appeared for the general pasteboard during
  M1, on 2026-12-05 (OQ-1).
