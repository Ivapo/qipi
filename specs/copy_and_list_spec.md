---
id: qp-001
title: copy-and-list
note: >
  `qipi copy <file>` puts a prompt on the clipboard, checks and records it; `qipi` lists
  the records and puts one back.
status: accepted
last_updated: 2026-12-05

phases:
  - name: "Phase 1 — qipi copy and the list"
    reviewed: 2026-12-05
    shipped: 2026-12-05
    cut: null
    by: null

extends: null
supersedes: null
superseded_by: null
related: []
reference: null
---

# Copy and list

## 1. Goal

macOS has one clipboard slot. Agent sessions put prompts on it for their user to paste, and
a prompt not pasted yet is destroyed by the next copy, whether another session's or the
user's own.

**The observable: an overwritten prompt is back on the clipboard, byte for byte, picked
from a list that shows where it came from.**

```
$ qipi copy notes/review-the-parser.txt     # run by an agent session in api-server
$ qipi copy notes/next-step.txt             # run by another in web-shop; the first is gone
$ qipi
   web-shop     next-step.txt           16:01   ● on clipboard
 > api-server   review-the-parser.txt   15:40
 enter copy again    p preview    q quit
```

Enter on the second row puts the first prompt back.

### 1.1 Non-goals

- No watcher, daemon or background process. Only `qipi copy` records. The user's ⌘C copies,
  and any copy made with `pbcopy`, leave no record, including one by an agent session that
  forgot to use qipi. Telling sessions to use qipi happens outside this repository.
- Not in Phase 1, and not designed here: a mark for unpasted prompts, `qipi --follow`, a
  panel that reads it.
- No piped input, no deleting or pruning, no search, no config file, no sync, no
  encryption.
- UTF-8 text only. macOS only.
- Nothing is published to crates.io without the owner's explicit yes.

## 2. Design

### 2.1 Shape

Package `qipi-cli`, one binary `qipi`, Rust with Ratatui. The package name differs because
`qipi` on crates.io is an unrelated project. There is no `[lib]`: the binary is the product,
and a published library target would be an API promise nothing here makes.

Two commands: `qipi` (the list) and `qipi copy <file>`, plus `--help` and `--version`.
Anything else, including `copy` with no file, with `-`, or with two files, is a usage error
(exit 2) that touches nothing.

### 2.2 The clipboard is read and written as bytes

**Decision: qipi calls `NSPasteboard` itself and runs neither `pbcopy` nor `pbpaste`.**
`man pbcopy` says both take their encoding from the locale variables and fall back to the C
encoding when none can be determined. A command run by an agent session cannot be assumed
to have a UTF-8 locale. With no external tool, the locale is not an input at all.

- Write: clear the pasteboard, then set the file's bytes as data of type
  `public.utf8-plain-text` (`NSPasteboardTypeString`).
- Check: read the data of that same type back and compare it with the file's bytes. Equal
  means every byte, same length. The text is not trimmed, normalised or re-encoded.
- Use the data calls, not the string calls: a string conversion in between is a place for a
  byte-order mark or similar to be lost.

The binding is `objc2-app-kit`. A higher-level clipboard crate is acceptable only if it
offers both raw typed data and a pasteboard chosen by name (§2.9).

Unlike `pbcopy`, a file beginning with an RTF or EPS header is still copied as plain text.

### 2.3 What is accepted

Checked before the pasteboard is touched. Each failure exits 1, says why, changes nothing
and records nothing.

- The path must be a readable regular file (symlinks followed).
- The bytes must be valid UTF-8. The message gives the offset of the first invalid byte.
  The clipboard type is Unicode text, so anything else would need converting, and a
  converted prompt is not byte for byte.
- The file must not be empty. Copying it would only destroy what is on the clipboard.

Everything else is kept exactly: byte-order mark, CRLF, trailing newlines or none, NUL,
composed or decomposed characters.

Piped input is not accepted (decision, recorded: owner, 2026-12-05). `qipi copy` takes a
file, so there is no way to copy through qipi without a record.

### 2.4 Order, and what a failed check does

1. Resolve the clipboard and records directory (§2.9).
2. Read and check the file (§2.3). Collect time, working directory and session id.
3. Write the pasteboard, read it back, compare.
4. Write the record, **whether or not step 3 succeeded**.

**A failed check still records** (decision, recorded: owner, 2026-12-05). The likeliest
cause is another copy landing in between, which is the case qipi exists for; the text must
be recoverable from the list. The command still fails.

Exit 0 only when the check passed **and** the record was written; one line on stdout says
so. Otherwise exit 1, and stderr says which of these is true: the text did not arrive but
is recorded; the text is on the clipboard but was not recorded; neither. qipi does not
retry, and does not restore what was on the clipboard before.

A copy that overwrites the clipboard after the read-back cannot be detected. That is what
the list is for.

### 2.5 Records: where, who can read them, how long

**Where:** `~/Library/Application Support/qipi/records/`, `~` being `$HOME` (§2.9). It is
the platform's place for application data and is outside every repository.

**Who:** the `records/` directory is mode 0700 and each record 0600, set explicitly rather
than left to the umask; `qipi copy` re-applies 0700 to the directory. This bars other user
accounts. It does not bar other processes running as the same user, agent sessions
included, and it does not keep the text out of backups. Records are not encrypted.

**How long:** all of them (decision, recorded: owner, 2026-12-05). qipi has no delete path.

**Format:** one JSON file per record, named from the UTC time to the microsecond and the
process id. It is written under a temporary name in the same directory and renamed, so the
list never reads half a record and concurrent copies need no lock. A shared append-only
file is rejected for needing one.

| Field | Content |
|---|---|
| `version` | `1` |
| `copied_at` | RFC 3339, UTC, with fraction |
| `cwd` | absolute working directory (§2.6) |
| `session_id` | string or null (§2.7) |
| `file` | the argument if absolute, else `cwd` joined with the argument as given; symlinks not resolved |
| `text` | the file's content; its UTF-8 encoding equals the file's bytes |

The text is stored because drafts get edited afterwards. Whether the check passed is not
stored (decision, recorded: review, 2026-12-05): the command reports it when it happens
(§2.4), and in the list the mark answers the question that matters later, whether the text
is on the clipboard now. Recovery is the same either way. A record that cannot be parsed is
skipped, and the list says how many were skipped. Temporary files are ignored.

### 2.6 Where a prompt came from

**The working directory of the `qipi copy` process**, as the system reports it (symlinks
resolved). It always exists, needs no marker file, and is where an agent session's commands
normally run. The list shows its last
component, the preview the full path.

Rejected: the nearest git root (a session's folder need not be a repository); walking up to
some marker file (ties qipi to one tool's layout); the source file's directory (says where
the draft sits, not who copied it). `CLAUDE_PROJECT_DIR` was not among the variables set in
an agent session's shell command when checked on 2026-12-05.

The limit: a command that changes directory first records that directory.

### 2.7 The session id

`CLAUDE_CODE_SESSION_ID` from the environment if set and non-empty, else null. Never
required. It is shown in the preview, not in the list. It is a variable observed in Claude
Code, not a contract this project controls.

**Measured on 2026-12-05, Claude Code 2.1.337, command-line session:** the variable **is
set in a command the user types with `!`**, and holds the same value as in the commands
that session's agent runs. So `!qipi copy` records a session id too. One observation on one
version; resumed and cleared sessions were not tried.

### 2.8 The list

Each row: last component of `cwd`, file name of `file`, time (`HH:MM` today, the date
otherwise, local time), and `● on clipboard` where it applies. Newest first, selection on
the newest. With no records it says so.

| Key | Effect |
|---|---|
| ↑ ↓, k j | move the selection; in the preview, scroll |
| Enter | put the selected record's text back (§2.2 write and check) |
| p | open or close the preview of the selected record |
| q, Ctrl-C | quit |

- **These keys and no others; j and k kept** (decision, recorded: owner, 2026-12-05). k and
  j move as ↑ and ↓ do, to match the owner's other terminal tools. Ctrl-C stays because the
  list puts the terminal in raw mode, where Ctrl-C arrives as a key and not as an
  interrupt; left unhandled, the usual way out would do nothing.
- **Enter writes no new record** and the list stays open (decision, recorded: review,
  2026-12-05). A record says which directory copied what. The text is already in one, and
  the list has no directory of its own to record, so a second row would repeat the text
  under the wrong place. The status line reports the check's result.
- **The mark** goes on every record whose text equals, byte for byte, the clipboard's
  `public.utf8-plain-text` data (decision, recorded: review, 2026-12-05). It is a statement
  about content, not about who copied it: when two records hold the same text, both are on
  the clipboard, and marking only one would be an arbitrary pick that also leaves Enter on
  the older one looking as if it did nothing. It is computed when the list opens and after
  each key press; there is no timer, so it can go stale while the list sits idle (OQ-3).
- **Preview:** directory, file path, time, session id, and the text.
- **Display never sends control characters to the terminal.** Every character for which
  Rust's `char::is_control` holds is shown as a placeholder: a C0 control or DEL as its
  Unicode control picture (U+2400 plus its code, DEL as U+2421, so ESC shows as `␛`), any
  other as U+FFFD. Two exceptions, in the preview only: a newline breaks the line, and a tab
  becomes spaces to the next multiple of 8 columns. So a CRLF text shows `␍` at each line
  end in the preview. In the list's names a tab and a newline are placeholders too. The
  stored and re-copied bytes are unchanged.
- If stdin or stdout is not a terminal, `qipi` exits 1 with a message instead of drawing.
- The terminal is restored on quit and on panic.

### 2.9 Tests never reach the real clipboard or records

Two test seams, as environment variables:

- `QIPI_PASTEBOARD=<name>`: use the pasteboard of that name instead of the general one.
- `QIPI_HOME=<dir>`: keep records under `<dir>/records/`.

**They fail closed in both directions.** A *debug-kind* build, meaning code compiled with
debug assertions or for a test (`cfg(any(test, debug_assertions))`), **requires both**. A
*release-kind* build **refuses either**. A refusal exits 1, naming the variable, before any
file, pasteboard or record is touched. So a test that forgets one fails instead of reaching
the real thing, and a stray variable cannot silently divert an installed qipi. Test code
counts as debug kind so that a test run with `--release` keeps every guard below.

- One pure function, `resolve` in `src/targets.rs`, takes the environment as a map and the
  build kind and returns the targets or the refusal:
  - a variable is *set* when it is present, even if empty;
  - debug kind: both must be set and non-empty. `QIPI_PASTEBOARD` must begin with
    `qipi-test-`, which also excludes the general pasteboard. `QIPI_HOME` must be absolute,
    have no `..` component, and must not be or lie under the default directory, compared
    by path components and ignoring case, since APFS volumes usually ignore it;
  - release kind: either variable set, even empty, is a refusal;
  - the default directory is `$HOME/Library/Application Support/qipi`, with `HOME` taken
    from the map; where it is needed, an unset, empty or relative `HOME` is a refusal.
- `main` parses the arguments first, so a usage error exits 2 before `resolve` runs; then it
  calls `resolve` with the process environment; then it reads the file.
- `generalPasteboard` is called in exactly one function in `src/`, and nowhere in `tests/`.
  That function panics in a debug-kind build, so a unit test that skips `resolve` cannot
  reach it either. The function that opens a pasteboard by name refuses the general
  pasteboard's name (`NSPasteboardNameGeneral`) in every build.
- The function that writes a record panics in a debug-kind build when its directory is, or
  lies under, the default directory computed from the process's own `HOME`, compared as
  `resolve` compares, and also when that `HOME` is unset, empty or relative. The check is a
  pure predicate over the directory and the `HOME` value, tested in a table, so no test
  aims the guard at the real directory.
- Integration tests run the binary against a pasteboard named `qipi-test-` plus a part
  unique to the test, and read it with their own AppKit code (a dev-dependency), so the
  check does not trust qipi's reader. Each releases its pasteboard afterwards with
  `releaseGlobally`, from a `Drop` so that a failed assertion still releases it.
  `objc2-app-kit` 0.3.2 does not bind that method; call it with `objc2::msg_send!`. The
  tests carry a `compile_error!` under `cfg(not(debug_assertions))`, so they fail to compile
  without debug assertions.
- The copy flow and the list take their clipboard as a parameter. Unit tests pass an
  in-memory one, which can also be told to fail or to return other bytes.
- Tests set or remove `CLAUDE_CODE_SESSION_ID` themselves, never inheriting it.

The cost: during development `cargo run` needs both variables set.

That a named pasteboard serves a plain command-line process, and keeps its content after
the writer exits, was measured before the build (OQ-2).

### 2.10 A risk not yet measured

Apple has announced that macOS will alert the user when an app reads the general
pasteboard programmatically. The SDK's `NSPasteboard.h` (macOS 26.5 SDK,
`NSPasteboardAccessBehavior`, macOS 15.4 and later) documents the defaults: the general
pasteboard asks upon programmatic access, every other pasteboard always allows it, and
access that is both user originated and paste related is always allowed. The check (§2.2)
and the mark (§2.8) are programmatic reads of the general pasteboard and are not paste
related. Published reports found on 2026-12-05 say the alert was not enforced by default
as of mid-2026; nothing has been verified on the build machine. A named test pasteboard
defaults to always allow, so only the manual gate step can show it (OQ-1).

> **CORRECTED 2026-12-05 —** "nothing has been verified on the build machine", and the
> heading's "not yet measured", no longer hold. At Phase 1's gate M1 on macOS 26.6.2
> (25G83), a release build reading and writing the general pasteboard raised no privacy
> alert at any step (OQ-1, §5 PR4). What remains unmeasured is OQ-1's second half: what
> the check and the mark do if the alert comes to be enforced.

## 3. Open questions

- **OQ-1** — Does the pasteboard privacy alert (§2.10) appear for qipi on the general
  pasteboard, and if it comes to be enforced, what do the check and the mark do?
  *(needs-input: observed at Phase 1 gate M1; not a blocker unless an alert appears)*
  **First half observed 2026-12-05, at M1: no alert.** On macOS 26.6.2 (25G83), with a
  release build on the general pasteboard, no pasteboard privacy alert appeared at any
  step: `qipi copy` and its check, the list's mark, or Enter and its check (§5, PR4).
  **The second half stays open:** what the check and the mark do if the alert comes to be
  enforced.
- **OQ-2** — ~~Does a named pasteboard work from a plain command-line test process, and does
  its content outlive the writing process? §2.9 and gate A1 depend on it.
  *(answerable by experiment: settle in review, before the build)*~~
  **RESOLVED 2026-12-05, by experiment: yes to both.** Run outside the repository on
  macOS 26.6.2 with `objc2-app-kit` 0.3.2 and Rust 1.97.1, on uniquely named pasteboards
  only. A process with no app bundle, with `LANG`, `LC_ALL` and `LC_CTYPE` unset and also
  under `cargo test` on its worker threads, wrote seven fixtures of A1's kinds and a 2 MB
  file with `clearContents` and `setData:forType:`. After it exited, a separate Rust process
  and an independent Swift reader each read back identical bytes with `dataForType:`. The
  pasteboard then listed `public.utf8-plain-text` and `NSStringPboardType`. After
  `releaseGlobally` a read returned nothing. Landed in §2.9.
- **OQ-3** — Should the mark refresh on a timer while the list is open? *(design call,
  after use)*
- **OQ-4** — Records are never deleted. When does their number or size make a limit or a
  delete command worth having? *(deferred by evidence)*
- **OQ-5** — Two directories with the same last component look alike in the list. Show more
  of the path then? *(deferred by evidence)*

## 4. Implementation phases

Strictly sequential; each is one plan-mode pass.

### Phase 1 — qipi copy and the list

*Produces the observable: yes.* After it, a prompt overwritten by a later copy can be picked
from the list and put back.

**Scope.** §2.1 to §2.9, and nothing from §1.1.

- `Cargo.toml`: package `qipi-cli`, binary `qipi`, **`publish = false`**, no `[lib]`.
  Dependencies: `ratatui`, `objc2-app-kit` and its foundation crate, `serde_json`, and what
  else the plan argues for. Dev-dependencies: `objc2` and `objc2-app-kit`, for the tests'
  own reader and `releaseGlobally`.
- `src/main.rs`: arguments, wiring, exit codes.
- `src/targets.rs`: `resolve` (§2.9).
- `src/clipboard.rs`: the clipboard interface and its `NSPasteboard` form (§2.2).
- `src/copy.rs`: the flow of §2.3 and §2.4.
- `src/records.rs`: write, read, order (§2.5).
- `src/list.rs`: list state, keys and drawing (§2.8).
- `tests/`: the binary-level checks below.

**Predictions**, written before any build. Each is recorded as held or not at close-out.

- **PR1** — Bytes set as `public.utf8-plain-text` data read back identical, including a
  byte-order mark, CRLF, NUL, combining marks and emoji, with `LANG`, `LC_ALL` and
  `LC_CTYPE` all unset.
- **PR2** — A named pasteboard works under `cargo test` with no app bundle, and its content
  is readable from another process after qipi exits.
- **PR3** — On the general pasteboard, `LANG=en_US.UTF-8 pbpaste` returns M1's file's
  exact bytes: the `NSPasteboard` write is what other programs receive.
- **PR4** — No pasteboard privacy alert appears on the build machine.
- **PR5** — In a release-profile test, loading 1,000 records whose text is 4,096 bytes each
  from a temporary directory, computing the mark against an in-memory clipboard and drawing
  once on the test backend takes under 200 ms. Process start, terminal setup and the real
  pasteboard read are not part of it.

**Exit gate.** All of A and M pass, and PR5's measurement is recorded.

*A — automated, in `cargo test`, never touching the real clipboard or records:*

- **A1 round trip.** For each fixture, a file under `tests/fixtures/` (non-ASCII with
  combining marks and emoji, `combining.txt`; byte-order mark; CRLF; no final newline;
  several final newlines; embedded NUL; RTF header; EPS header), the binary runs `copy`
  with the three locale variables unset, exits 0, and the test's own read of the named
  pasteboard equals the fixture's bytes.
- **A2 record.** That run leaves exactly one record under the temporary `QIPI_HOME`, with
  the expected `file`, `cwd` (the test's directory with symlinks resolved, since `/var` is
  a link to `/private/var`), `session_id` (a set value; null when unset and when empty) and
  `text` bytes; directory 0700 and file 0600 even under umask 000.
- **A3 refusals.** No argument, `-`, two files, and piped input with no argument exit 2;
  invalid UTF-8, empty file, missing file and directory exit 1. In each case a sentinel
  placed on the named pasteboard beforehand is still there and there is no record. `qipi`
  with its output piped exits 1 without drawing.
- **A4 failed check.** With an in-memory clipboard that returns other bytes, and one whose
  write fails, the copy exits 1, says the text did not arrive but is recorded, and a record
  holding the text exists.
- **A5 failed record.** With a regular file standing where the `records/` directory
  should be, the copy exits 1 and says the text is on the clipboard and was not recorded.
  With that and an in-memory clipboard whose write fails, it says neither.
- **A6 fail closed.** A table test of `resolve` over §2.9's rules: each variable unset,
  empty, without the `qipi-test-` prefix, relative, with a `..` component, equal to or
  under the default directory, and valid, in both build kinds; and `HOME` unset, empty and
  relative. A table test of the record-write guard's predicate. And the debug binary, with
  both variables removed and a temporary `HOME`, running `copy` on a **path that does not
  exist**: it must report the refusal, not the missing file, and leave `HOME` empty. (With
  a broken guard this still touches nothing.)
- **A7 the list**, on a test backend with fixture records: newest first with directory and
  file names; the mark on every row whose text matches, including two rows with the same
  text, and on none when nothing matches; j and k move the selection, and scroll the
  preview, as ↓ and ↑ do; Enter on an older row puts its bytes on the
  clipboard, marks that row and adds no record; `p` shows the full directory; a record
  whose text holds ESC and a tab shows `␛` and the tab's spaces in the drawn preview
  (Ratatui drops control characters itself, so their absence alone proves nothing); an
  unparseable record file is skipped and counted; `q` and Ctrl-C each quit.
- **A8 recovery.** A unit test over a named pasteboard and temporary records: run the copy
  flow for A, then B; build the list from those records; select A, press Enter: the
  pasteboard holds A's bytes.

Also: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and
`cargo build --release` pass, and `publish = false` is in `Cargo.toml`.
`git grep --untracked` finds `generalPasteboard` exactly once in `src/`, and none of
`generalPasteboard`, `NSPasteboardNameGeneral` or `Apple CFPasteboard general` in
`tests/`. It is a command rather than a test, so the search cannot find itself.

*M — by hand, run by the owner with a release build on their own clipboard. No agent session
runs these:*

- **M1** — `env -u LANG -u LC_ALL -u LC_CTYPE qipi copy tests/fixtures/combining.txt`,
  then copy something else with ⌘C, open `qipi`, select that record, press Enter, quit.
  `LANG=en_US.UTF-8 pbpaste | cmp - tests/fixtures/combining.txt` exits 0, and pasting
  into an application shows the text. Note whether macOS showed any pasteboard alert. (That
  fixture has no byte-order mark or NUL, which `pbpaste`'s own locale conversion could
  disturb.)
- **M2** — The records directory is where §2.5 says, with those modes.

No automated check drives the real terminal; M1 is what covers that wiring.

*Measurement:* PR5, by an ignored unit test that writes 1,000 such records to a temporary
directory and times the load, the mark and one draw on the test backend, run with
`cargo test --release --bins -- --ignored`. It never runs a release binary and never
touches the real records: a release-kind binary would refuse `QIPI_HOME`, and test code is
debug kind, so §2.9's guards hold in that run.

**Close-out.** Seed `rules/` from the built code, one file per subsystem, with `sources`
that together cover every file in `src/`, each with its cap; update the README (it says no
code exists); record each prediction's outcome in a dated `Phase 1 outcomes` note appended
at the end of this spec; state the commit plan in the phase's plan.

## 5. Phase 1 outcomes (2026-12-05)

Appended at close-out. The sections above stay as reviewed. Built on branch `qp-001-p1`.

**Predictions**

- **PR1 — held.** All eight A1 fixtures read back identical through the test's own reader,
  with `LANG`, `LC_ALL` and `LC_CTYPE` unset. They range from 13 to 88 bytes and cover
  combining marks and emoji, a byte-order mark, CRLF, no final newline, several final
  newlines, an embedded NUL, an RTF header and an EPS header.
- **PR2 — held.** Each A1 test reads its named pasteboard in the `cargo test` process,
  after the qipi binary has exited. No app bundle is involved. A8 passes on a named
  pasteboard too, from a unit test running on a test worker thread.
- **PR3 — held.** At M1, `LANG=en_US.UTF-8 pbpaste | cmp - tests/fixtures/combining.txt`
  exited 0.
- **PR4 — held.** No pasteboard privacy alert appeared at any step of M1, on macOS 26.6.2
  (25G83). The second half of OQ-1 stays open.
- **PR5 — held.** Predicted: under 200 ms. Measured: 35.4 ms on the first run. The
  ignored test, run once in the release profile, timed five runs: 35.4, 19.4, 16.3, 14.6
  and 14.0 ms.

**Gates**

- **A1 to A8 pass** in `cargo test`: 29 unit tests and 15 binary-level tests, plus PR5's
  ignored test.
- **The other checks pass:**
  - `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and
    `cargo build --release`;
  - `generalPasteboard` occurs exactly once in `src/`, and none of the three names
    occurs in `tests/`;
  - `publish = false` is set.
- **M1 passed**, run by the owner on 2026-12-05:
  - `qipi copy` exited 0;
  - after a ⌘C, the record's row had no mark;
  - Enter put the text back, and the row got the mark;
  - `pbpaste | cmp` exited 0;
  - the text looked right when pasted into an application.
- **M2 passed**, run by the owner: `records/` is `drwx------` and the one record is
  `-rw-------`.

**The build is one commit** (decision, recorded: owner, 2026-12-05). The plan named two,
copy first and then the list. But `main.rs` wires both commands and neither half compiles
alone, so an intermediate commit would have needed a `main.rs` written only to be
replaced.

**Dependencies beyond §4's list**, each argued in `Cargo.toml`:

- `libc`, for `localtime_r`. The `time` crate refuses to look up the local offset once a
  process has more than one thread, and AppKit may start threads of its own.
- `unicode-width`, already in the graph through Ratatui: the column a tab expands to in
  the preview.
- `serde` with `derive`, and `time` with `formatting`, `parsing` and `macros`: the record
  format, and its RFC 3339 time with a six-digit fraction.
- For tests only: `tempfile`; and `objc2-foundation`, beside §4's two, for `NSData` and
  `NSString` in the tests' own reader.

**Behaviour the spec does not spell out**, as built:

- The pasteboard is opened on first use, so a refused file never touches it. The check
  that refuses the general pasteboard's name runs before that, when the target is
  resolved.
- The preview wraps long lines to the terminal's width itself, so its scrolling knows
  where the text ends.
- Esc does nothing. It is not among §2.8's keys.
- `--help` and `--version` exit 0 after the arguments are parsed and before `resolve`
  runs, so a debug build answers them without the test variables.
