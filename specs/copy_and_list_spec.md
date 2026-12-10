---
id: qp-001
title: copy-and-list
note: >
  `qipi copy <file>` puts a prompt on the clipboard, checks and records it; `qipi` lists
  the records, live, and puts one back; `qipi --follow` streams them to a panel.
status: accepted
last_updated: 2026-12-10

phases:
  - name: "Phase 1 — qipi copy and the list"
    reviewed: 2026-12-05
    shipped: 2026-12-05
    cut: null
    by: null
  - name: "Phase 2 — the live list"
    reviewed: 2026-12-10
    shipped: 2026-12-10
    cut: null
    by: null
  - name: "Phase 3 — qipi --follow"
    reviewed: 2026-12-10
    shipped: 2026-12-10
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

  > **Updated 2026-12-10 —** `qipi --follow` is now designed, in §2.12 for Phase 3. The
  > panel that reads it is still not designed here: it lives outside this repository
  > (OQ-7). The unpasted mark is still not designed. Phase 2's live list (§2.11) and
  > Phase 3's stream watch the clipboard while they run, and record nothing: the first
  > non-goal above, that only `qipi copy` records, stands.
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

  > **Updated 2026-12-10 —** OQ-3 is resolved: Phase 2 makes the list live (§2.11). Until
  > Phase 2 ships, this bullet is what is built.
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

### 2.11 The live list (Phase 2)

Phase 1's list loads the records once and then blocks waiting for a key
(`src/list.rs:run`), so while it sits idle neither its rows nor its mark change. **Decided
by the owner, 2026-12-10, answering OQ-3:** the list is live, automatically, with no
refresh key. A copy made while it is open shows as a new top row, and the mark follows the
clipboard. About twice a second the list checks whether the clipboard or the records
directory changed, and redraws only when one did. The selection stays on the same record
when rows are added above it.

**The check** runs every 500 ms and reads two values, neither of them content:

- the clipboard's change count, `NSPasteboard`'s `changeCount`, which the pasteboard raises
  each time any program replaces its contents;
- the records directory's state: the result of one `stat` of its path, following
  symlinks. That is "absent" when nothing is there, the entry's file type and modification
  time when something is, or the error `stat` returned. Any difference from the state last
  seen is a change.

When the count differs from the last one seen, the check reads the clipboard's data once
and hands it to the caller, which recomputes the mark by §2.8's rule, unchanged. When the
directory's state differs, the caller reloads the records and recomputes the mark against
the bytes last read. When neither differs, nothing else is read and nothing is drawn.

The check never sleeps or blocks, and holds no timer: its caller decides when it runs. It
does not decide what a failure means either. A `stat` error is a state like any other,
and the reload it triggers is the caller's to handle (below).

**It starts with nothing seen.** Its first call therefore finds both changed, reads the
data and lets the caller load the records. The opening load and mark are that first
call's, so nothing lands unseen between opening and watching, and nothing is read twice.

**The order makes it lossless.** The check reads the count and the directory's state
before the data and the records, and stores what it read. A change that lands after that
moment differs from what was stored, so the next check catches it. The worst case is one
redundant reload.

**One gap is inside a single copy.** A copy to the pasteboard is two calls: clearing it,
which raises the count, then setting the data, which does not (measured in review,
2026-12-10). A check that lands between the two sees a new count and no text, and the
count will not move again when the text arrives. So when the first read after a count
change finds no text, the next check reads the data once more, even with the count
unchanged. A second read that also finds no text arms no third. That is one extra read
per such change, and it bounds the cost of a clipboard that holds no text at all, such
as a copied image. The limit: a writer that takes longer than one period between
clearing and setting is seen only at the next change or key press.

**A read that finds no text is a result, not a miss.** The check tells "not read" apart
from "read, and no text". The second clears the mark from every row, as §2.8's rule does
with no text to equal: an image copied over a marked prompt takes the mark off. A second
read draws only when the mark it computes differs from the one shown.

**Why the directory's modification time (decision, recorded: 2026-12-10).** A record
arrives by a rename into the directory (§2.5). Adding, renaming or removing an entry sets
the directory's modification time, which APFS keeps to the nanosecond. So one `stat` per
check notices every new record, and a record removed by hand too, with no thread, no new
dependency, and a cost that does not grow with the number of records. Rejected:

- listing the directory at each check: a thousand entries read twice a second to find,
  nearly always, nothing new;
- FSEvents, or a kqueue on the directory: a callback thread or unsafe system calls to
  deliver what a 500 ms poll already gives, and the events still have to be coalesced
  into one reload;
- a marker file that `qipi copy` touches: a second write per copy, and the copy flow
  changed for the list's sake.

The limit: two changes inside one timestamp tick look like one. A record's write syncs
the file between creating it under its temporary name and renaming it
(`rules/records.md`), which takes far longer than a tick. A check that lands in between
sees the temporary file's arrival, reloads and finds nothing new (temporary files are
ignored); the rename then sets a later time, and the next check reloads again.

**A reload replaces the rows whole**, through `src/records.rs:load` as at opening, rather
than reading only what is new. At a thousand records it costs tens of milliseconds
(PR5, PR8), once per copy, and there is no second loading path to keep in step with the
first. A reload that finds the same file names in the same order and the same count of
skipped files draws nothing. A new unparseable file changes only the count, and that is a
draw.

**The selection follows its record.** A record's identity in the list is its file name,
unique by §2.5's naming. After a reload the selection is on the record it was on, wherever
that record now sits, and an open preview stays on it at the same scroll. If the record is
gone, removed by hand, the selection takes the row now at the same position, or the last
row, and an open preview shows that row's record from its top. With no rows left, the
preview closes. A list that had no rows and gains some puts the selection on the newest.

**"Today" moves.** Which rows show `HH:MM` and which a date (§2.8) was fixed when the list
opened. A live list may stay open past midnight, so each check takes the time again, and
a change of local date counts as a change. Two clocks, for two jobs: the period is timed
on a monotonic clock, so a wall-clock step cannot stretch it, and "today" comes from the
wall clock.

**Keys stay as they are**, and each still redraws and recomputes the mark (§2.8), reading
the clipboard; those bytes become the bytes last read. Enter's own write raises the
change count, so the next check recomputes the mark once more: one redundant redraw,
accepted rather than special-cased. Keys do not postpone the check: it falls due 500 ms
after the last one, whatever arrived in between.

**A reload that fails**, for instance because a regular file now stands where the
directory was, keeps the rows on screen and says so in the status line. The next change
of state retries, and a reload that succeeds clears the message. Only at opening does an
unreadable records directory exit 1, as now. A change of permissions alone does not
change the directory's modification time, so it is not seen until something else changes.

**What watching costs on the general pasteboard.** While a list is open, every
replacement of the clipboard's contents, each ⌘C in any application, is followed within
500 ms by one programmatic read of its data. Phase 1 read only after a key press. §2.10
and OQ-1 apply at that frequency. Whether reading `changeCount` alone counts as access,
the SDK header does not say (OQ-6).

**Reads do not pile up (decision, recorded: owner, 2026-12-10, after Phase 3's review).**
`dataForType:` returns an object that is released only when an autorelease pool drains,
and a command-line process has no pool unless it makes one. Measured in Phase 3's review
on test pasteboards, with the calls qipi makes: a reader without a pool kept every text it
read, 37 reads of 1 MB adding 47 MB of resident memory and 16 reads of 4 MB adding 78 MB;
with each read inside a pool, the same runs grew by 10 and 14 MB from the start, and 438
reads of 1 MB by 10 MB. Reading the change count alone grew nothing, with or without a
pool. A list left open, reading after every ⌘C, would keep a copy of everything copied in
any application until it quits, and the stream (§2.12) for as long as it runs. So every
call into the pasteboard in `src/clipboard.rs:MacPasteboard`, the change count included,
runs inside `objc2::rc::autoreleasepool`, and the bytes read are copied out before the
pool drains. It is in the clipboard rather than in either loop, so the list and the
stream both get it.

**The check is its own module**, `src/watch.rs`, because `qipi --follow` (§2.12) uses the
same one. It knows nothing of the terminal, the list or "today": it takes the clipboard
and the records directory's path, and everything above that is not the caller's is its
own, the opening state and the second read included.

### 2.12 qipi --follow (Phase 3)

**Decided by the owner, 2026-12-10:** a stream that a panel program can read, modelled on
`oko --follow`. It is show-only: the panel lists the records and the mark, and putting a
record back from the panel is not in it.

```
$ qipi --follow
{"qipi":"<version>","schema":1}
{"rows":[{"copied_at":"2026-12-10T16:01:07.412907Z","cwd":"/Users/someone/web-shop","file":"/Users/someone/web-shop/notes/next-step.txt","id":"20261210T160107.412907Z-4711","on_clipboard":true},{"copied_at":"2026-12-10T15:40:12.123456Z","cwd":"/Users/someone/api-server","file":"/Users/someone/api-server/notes/review-the-parser.txt","id":"20261210T154012.123456Z-4689","on_clipboard":false}],"total":2}

```

The last line is a keepalive.

**A process and a serialized stream, not a library**, for oko's reason: a panel that wants
qipi optionally must degrade to nothing when qipi is absent, which a compile-time
dependency never is. And the package has no `[lib]` (§2.1).

**The command line.** `qipi --follow`, with nothing else; anything more is a usage error,
exit 2. It resolves its targets like every other command (§2.9), so a test runs it on a
named pasteboard and a temporary `QIPI_HOME`, and an installed qipi refuses both
variables. It needs no terminal, never touches one, and never reads stdin.

`qipi --version` is the probe a consumer runs first. It already answers before `resolve`
(§5), so it needs no setup and touches nothing. It prints `qipi <version>`, and the
version says whether the stream is there (decision, recorded: owner, 2026-12-10): Phase 1
shipped as 0.1.0, Phase 2 ships as 0.2.0 and Phase 3 as 0.3.0, so a version below 0.3.0
has no stream. The fallback stays: a qipi built before Phase 3 answers `--follow` with
its usage on stderr and exit 2, and writes nothing to stdout; unlike an oko predating its
stream, it never takes over a terminal. So exit 2 with nothing on stdout also tells a
consumer this qipi has no stream, whatever its version says.

**The header**, once and first: `{"qipi":"<crate version>","schema":1}`. It is written
only after the targets resolve and the first load succeeds, with the first snapshot right
behind it, so a failure before that leaves stdout empty (end 3 below). A consumer that
meets a `schema` it does not know shows nothing and says so. A key added later keeps
schema 1, because a consumer ignores a key it does not read; removing a key, or changing
what one means, raises it.

**A line** is one snapshot, which replaces the one before: `{"rows":[…],"total":N}`.
`rows` holds the newest 50 records, newest first, in the list's order; `total` is the
number of records loaded. With no records, or no records directory yet, the line is
`{"rows":[],"total":0}`, which is a state like any other. Each row has these keys, in
this order, and no others:

| Key | Value |
|---|---|
| `copied_at` | the record's time in UTC, formatted as `qipi copy` writes it (`src/records.rs:COPIED_AT`): RFC 3339 with a six-digit fraction. For a record qipi wrote, that is the stored string (§2.5) |
| `cwd` | as stored, whole |
| `file` | as stored, whole |
| `id` | the record's file name without `.json`: unique, never changes, and what a panel keeps its selection on |
| `on_clipboard` | `true` on every record whose text equals the clipboard's data, byte for byte (§2.8), else `false` |

**What a line carries, and why (decision, recorded: 2026-12-10).** A row carries what a
row of the list shows, in the raw form qipi holds it, and nothing that only the preview
shows.

- **No text.** The panel is show-only, and the list's own rows show no text. A line is
  written again whenever the mark moves, so with the text in it every ⌘C would resend up
  to fifty prompts, each of them kilobytes long, for a panel that draws none of them. And
  the stream would copy every prompt into a second program's memory, and into whatever
  that program logs or keeps in its scrollback, where nothing qipi sets applies. If a
  panel ever puts a record back, it names the record by `id`, and the text never has to
  cross the pipe.
- **No session id.** The list shows it only in the preview. It is also a value qipi only
  observes (§2.7), and a panel has nothing to join it with.
- **Raw values, not drawn ones.** `cwd` and `file` are whole, as oko's `path` is; taking
  the last component and the file name is the panel's drawing. Time is where qipi parts
  from oko, which publishes an age bucket so that its reader runs no clock. `copied_at` is
  the instant: whether a row reads `HH:MM` or a date depends on "today", which changes
  while the stream runs. A line that carried the drawn time would have to be rewritten at
  midnight, with nothing in the records having changed. So the panel formats the time
  itself, and redraws at local midnight on its own, since no line arrives then. A path
  may hold control characters. JSON escapes the C0 controls, ESC among them, but passes
  DEL, the C1 controls and U+2028 through as they are. Keeping all of them away from a
  terminal is the panel's job, as §2.8 makes it the list's.
- **Fifty rows, and the count.** Records are never deleted (OQ-4), so a line that carried
  every one of them would grow without bound. A row is about 120 bytes plus its `cwd` and
  `file`; with 80 bytes of each it is 280 bytes, so a thousand records would make a line
  of 280 KB, resent on every ⌘C. A panel is a few rows tall. Fifty such rows cover any
  panel at 14 KB, and `total` tells the panel how many exist. The cost: a record older than
  the newest fifty that is on the clipboard shows in no row. The prompt worth putting back
  is a recent one. **Accepted by the owner** (decision, recorded: owner, 2026-12-10): such
  a record shows in no row of the stream, and the full list is `qipi`.

**Quietness.** The stream uses Phase 2's check (§2.11). On a change it reloads or
re-marks, builds the line, and writes it only if it differs from the last line written. A
⌘C of text that no record holds, when none was marked, changes the count but not the line,
so nothing is written.

**The keepalive.** A bare newline is written 5 s after the last write, so a reader that
has gone away is noticed within one interval. The loop sleeps until the earlier of the
next check (500 ms after the last) and the keepalive's deadline, so the interval is 5 s
and not rounded up to a check. It needs no thread of its own, unlike oko's, whose writer
wakes only on a change.

**What the loop keeps.** The records last loaded, texts included, so that a clipboard
change alone re-marks without a reload; the clipboard's last result, bytes or no text,
because a reload marks against it (§2.11); the last line written; and the time of the
last write. Nothing else.

**Three ways it ends**, and stdout carries the header, snapshots and keepalives, nothing
else. stderr carries nothing until the stream ends, and then at most one line:

1. The reader goes away. The next write fails, because Rust ignores `SIGPIPE`; the
   process exits 0, within 5 s.
2. A failure mid-stream, such as a regular file standing where the records directory
   was, so that a reload fails: one line on stderr, exit 1. Unlike the list (§2.11), the
   stream does not keep its rows and wait: a reader cannot see a status line.
3. A failure before the first line, such as a refusal (§2.9), a pasteboard that will not
   open, or unreadable records: one line on stderr, exit 1, and stdout stays empty.

**Reads do not pile up** (§2.11). A stream that runs for hours is where it matters most:
without the pool it would keep, in its memory, a copy of everything copied in any
application. A15 checks it for the stream.

**What it costs on the general pasteboard.** The stream reads the clipboard's data after
every change for as long as its reader keeps it running, likely hours where a list is open
for minutes. §2.11's paragraph on watching applies with that duration (OQ-1, OQ-6)~~, and
M4 observes it~~.

> **Updated 2026-12-10 (decision, recorded: owner) —** M4 observes a few minutes of the
> stream, not hours: the owner cut it before running it (Phase 3, M4). Whether an alert
> appears only after hours of running stays open in OQ-6, watched in normal use.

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
- **OQ-3** — ~~Should the mark refresh on a timer while the list is open? *(design call,
  after use)*~~
  **RESOLVED 2026-12-10, by the owner after use: yes, and the rows too.** The list checks
  the clipboard's change count and the records directory every 500 ms and redraws when
  either changed; no refresh key. Landed in §2.11, built by Phase 2.
- **OQ-4** — Records are never deleted. When does their number or size make a limit or a
  delete command worth having? *(deferred by evidence)*
- **OQ-5** — Two directories with the same last component look alike in the list. Show more
  of the path then? *(deferred by evidence)*
- **OQ-6** — Does reading the general pasteboard's `changeCount` count as programmatic
  access for §2.10's privacy alert? The SDK header (`NSPasteboard.h`, macOS 26 SDK)
  documents the property without saying. Phases 2 and 3 read it twice a second for as
  long as a list or a stream is open, and read the data once after each change.
  *(needs-input: observed by the owner at Phase 2 gate M3, on the general clipboard, and
  ~~over a run of an hour or more at Phase 3 gate M4~~ at Phase 3 gate M4, over a few
  minutes (decision, recorded: owner, 2026-12-10; an alert that appears only after a long
  run is watched in normal use). No automated gate can observe it: a
  test pasteboard always allows access. Not a blocker unless an alert appears; if one
  does, it joins OQ-1's second half.)*
  **The list's half observed 2026-12-10, at M3: no alert.** On macOS 26.6.2 (25G83), with
  0.2.0 installed and the list open on the general clipboard, reading `changeCount` twice
  a second and the data after the change, no pasteboard privacy alert appeared, while the
  list sat open or at the `qipi copy` (§6). ~~**The stream's half stays open**: a run of an
  hour or more, with copies from other applications, at Phase 3's M4.~~
  **The stream's half observed 2026-12-10, at M4 as cut: no alert.** On macOS 26.6.2
  (25G83), with 0.3.0 installed and `qipi --follow` running on the general clipboard for
  about a minute, through one `qipi copy` and a ⌘C in another application, no pasteboard
  privacy alert appeared (§7). **What stays open** is an alert that appears only after a
  long run. The owner cut M4 from an hour or more to a few minutes before running it
  (decision, recorded: owner, 2026-12-10), so no run of hours has been observed; it is
  watched in normal use, and an alert, if one appears, joins OQ-1's second half.
- **OQ-7** — What would a panel program have to build to show qipi's records from
  `qipi --follow` (§2.12)? *(needs-input: for the panel's own project to decide. Nothing in
  this repository waits on it, and nothing is written there from here.)* The brief below
  is meant to be read without this spec. Seen from this side, a panel that already reads
  `oko --follow` would need:
  1. **What the stream is.** qipi keeps the prompts that agent sessions copy with
     `qipi copy`. `qipi --follow` reports them, newest first, and which of them is on the
     clipboard now. It is show-only: no prompt text, no session id, and nothing that puts
     a prompt back.
  2. **A probe.** Run `qipi --version` once, with a short timeout, and read its stdout:
     `qipi X.Y.Z`. Absent, failing, or any other output means the panel shows nothing and
     reports no error. The stream exists from 0.3.0, comparing major, minor and patch as
     numbers, not as text: an older qipi answers with an older version, and the panel
     shows nothing for it either, without starting the stream. A build that reports 0.3.0
     or later and still answers `--follow` with exit 2 and nothing on stdout is handled by
     item 4, as having no stream.
  3. **A child.** Spawn `qipi --follow` with stdin null and stdout and stderr piped, from
     an environment without `QIPI_PASTEBOARD` and `QIPI_HOME`, and with `HOME` set to an
     absolute path. The qipi on `PATH` must be an installed release build: a release build
     refuses to run if either variable is set, even empty, and a debug build refuses to run
     without both. Kill and reap the child when the panel closes; qipi also exits by itself
     within about 5 s once its stdout is closed.
  4. **How it ends, by exit status.** Exit 2 with nothing on stdout: this qipi predates the
     stream; show nothing and report no error (its stderr is the usage text, not a reason).
     Exit 1: a failure, with or without lines before it; stderr's one line is the reason.
     qipi writes nothing to stderr before it ends, so reading stderr after the end is safe.
     Exit 0 happens only after the panel has closed its end.
  5. **The header.** The first line is `{"qipi":"<version>","schema":1}`. A `schema` other
     than 1 means show nothing and say so. Keys not listed here are to be ignored: one
     added later keeps schema 1.
  6. **The lines.** Blank lines are keepalives, one every 5 s; skip them. Every other line
     is a whole snapshot that replaces the last, `{"rows":[…],"total":N}`, written only
     when it differs from the one before. The first arrives right after the header,
     without being asked. `{"rows":[],"total":0}` means there are no records yet, not
     that the stream is still starting. A line that does not parse ends the stream.
  7. **The rows**, newest first, at most 50; `total` counts all the records. Keys:
     `copied_at`, an RFC 3339 instant in UTC; `cwd` and `file`, whole absolute paths;
     `id`, stable and unique; `on_clipboard`, true or false. Draw, for each, the last
     component of `cwd`, the file name of `file`, the local time of `copied_at` (`HH:MM`
     today, the date otherwise), and a mark where `on_clipboard` is true. Keep the
     selection on `id`. "Today" is the panel's to track: at local midnight it redraws on
     its own, because no line arrives then. Replace control characters before drawing:
     JSON escapes the C0 controls, but DEL, the C1 controls and U+2028 arrive as they are.
  8. **No put-back.** `id` is there so that a later version could add one by naming the
     record, without changing the schema; none is designed.
  9. **What running it costs.** While the stream runs, qipi reads the general clipboard
     after every change to it, in any application. Whether macOS's pasteboard privacy
     alert would appear for that, and which application it would name, has not been
     observed over a long run (OQ-1, OQ-6; Phase 3's M4).
  10. **Its own choices:** where the card sits, how many rows it shows, and what it shows
      when no row it has is marked. A marked record older than the newest 50 is in no
      row, so "no row marked" does not mean that nothing qipi recorded is on the
      clipboard; the full list is `qipi`.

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

### Phase 2 — the live list

*Produces the observable: yes.* The list is where an overwritten prompt is picked from.
After this phase, a list left open shows a prompt copied a moment ago as its top row, and
takes the mark off a row as soon as another copy replaces it, without a key press first.
Without it, a list open in a tab shows a mark that may be minutes old, and that is the
signal the user goes by to decide what to put back.

**Scope.** §2.11, and §2.12's sentence on versions for 0.2.0; nothing else. Not in it:
the unpasted mark, `qipi --follow` (Phase 3), deleting records (OQ-4). Phase 1's
behaviour is unchanged except where §2.11 says otherwise, and `--version` prints the new
version.

- `src/clipboard.rs`: `src/clipboard.rs:Clipboard` gains the change count.
  `src/clipboard.rs:MacPasteboard` returns `changeCount`, through the pasteboard it already
  opens, so §2.9's single call to `generalPasteboard` stays single.
  `src/clipboard.rs:MemClipboard` raises its count on each write; it can be given bytes as
  another program's copy would give them, and be cleared without data as a copy is
  between its two calls; and it counts its data reads and its change-count reads, for A9
  and A10. Every call into the pasteboard in `src/clipboard.rs:MacPasteboard`, the change
  count included, runs inside `objc2::rc::autoreleasepool`, and the bytes read are copied
  out before the pool drains (§2.11, "Reads do not pile up").
- `Cargo.toml`: `version = "0.2.0"` (decision, recorded: owner, 2026-12-10; §2.12), with
  the package's entry in `Cargo.lock`.
- `src/watch.rs`, new: the check (§2.11). It starts with nothing seen and keeps the last
  count and directory state seen. One call reads both and stores them. It reads the data
  when the count changed, and once more at the next call when the first read after a
  count change found no text; a second read never arms a third. It returns one of three
  outcomes for the clipboard: not read; read, no text; read, these bytes. And it returns
  whether the directory's state changed. It never sleeps or blocks. The 500 ms period is
  a named constant there.
- `src/records.rs`: `src/records.rs:Loaded` pairs each record with its file name.
  `src/records.rs:Record` is unchanged, so the copy flow is not touched.
- `src/list.rs`: the mark computed from given bytes, as well as from a read; a reload that
  keeps the selection; and the date taken again at each check (§2.11). `src/list.rs:run`
  waits for an event for at most the time left until the next check, runs the check when
  it falls due, and draws after an event or a change and at no other time. It is generic
  over Ratatui's backend, so that A10 drives it on the test backend. It takes its event
  source and its two clocks as parameters: crossterm's `event::poll` and `event::read`, a
  monotonic clock and the wall clock from `main`, scripted ones in tests.
- `src/main.rs`: `src/main.rs:list_command` makes the check, takes the opening load and
  mark from its first call, and passes the check, the event source and the clocks.
- `tests/`: A11, under a pseudo-terminal, through `libc`, already a dependency. The child
  runs with the pseudo-terminal's slave as its controlling terminal (`login_tty` in
  `pre_exec`), because crossterm takes the size from `/dev/tty`, and without that the
  list would draw at the size of whatever terminal ran `cargo test`. The pseudo-terminal
  is given a size, because one of 0×0 gets nothing drawn. A thread reads the master side
  throughout, because a first draw is larger than the pseudo-terminal's buffer and the
  child would block writing it. A11 and A16 go in `tests/list.rs`, on the same harness.

**Predictions**, written before any build. Each is recorded as held or not at close-out.

- **PR6 — a copy reaches the open list within 600 ms.** From `qipi copy` exiting to the
  new row reaching the terminal: never over 600 ms, which is one check period plus a
  reload and a draw of a few records; 250 ms on average over A11's five copies, give or
  take 150 ms. The mean of five delays spread evenly over one 500 ms period has a
  standard deviation of about 65 ms, so ±100 ms would miss in about one run in eight with
  nothing wrong.
- **PR7 — an idle list costs under 0.1% of one core.** A check that finds nothing changed
  (one change count, one `stat`) takes under 100 µs on average over 1,000 checks, on a
  named pasteboard, with 1,000 records in the directory. Two checks a second then come to
  under 0.2 ms of CPU a second. Over 30 idle seconds, the open list uses under 30 ms of
  CPU time.
- **PR8 — a thousand records cost under 150 ms per copy.** With 1,000 records of 16 KB
  each, four times PR5's size, in the release profile: a reload after one new record,
  with the mark and one draw, under 150 ms. A clipboard change alone, which is the mark
  over 1,000 records and one draw, under 5 ms.

**Exit gate.** A9 to A11 and A16 pass, Phase 1's A1 to A8 still pass, PR6 to PR8's
measurements are recorded, and M3 passes.

*A — automated, in `cargo test`, never touching the real clipboard or records:*

- **A9 the check**, unit tests with `MemClipboard` and a temporary records directory:
  - the first call reports both changed and reads the data once;
  - nothing changed: the check says so, the clipboard's data is not read, and no record is
    loaded;
  - another program's bytes raise the count: the mark moves to every matching row, or to
    none;
  - the clipboard cleared without data, then given bytes with no further rise of the
    count: the next check reads the data again and the mark follows the bytes; a check
    after that, with nothing changed, reads nothing;
  - the clipboard cleared and left without text while a row holds the mark: the mark
    leaves every row; over the next five checks the data is read exactly once more, and
    that read draws nothing;
  - a record written into the directory becomes the top row, and gets the mark when its
    text equals the bytes last read, with no data read for it. With the selection on the
    third row, after two more records land the selection is on the same record, now the
    fifth row; with the preview open on it, the preview still shows it at the same scroll;
  - a record file removed: its row goes, and a selection that was on it moves to the row
    now at its position, or to the last;
  - only a temporary file appears: no draw;
  - the directory absent at opening, then created by a copy: the record appears, selected;
  - the directory replaced by a regular file: the rows stay and the status line says the
    reload failed; the directory restored with a new record: the record appears and the
    message is gone;
  - the wall clock moved past local midnight: a draw, and the rows of the day before now
    show their date.
- **A10 the loop**, a unit test with a scripted event source and clock, on the test
  backend, counting draws: one draw at opening; twenty check periods with nothing changed
  add none; a raised count adds one; a new record adds one; a key adds one; a resize adds
  one. With a key arriving every 100 ms of scripted time, the check still runs every
  500 ms, as `MemClipboard`'s count of change-count reads shows. A wall clock stepped
  back an hour does not delay the next check.
- **A11 the binary under a pseudo-terminal**, 120 columns by 40, as the child's
  controlling terminal, with the test variables and fixture records. After the first
  draw, the test runs `qipi copy` with the same variables on a file whose name carries a
  token. Each token is made of characters that appear nowhere on the screen before it, in
  no row, footer or status text and no earlier token, so that every cell it covers
  changes and the redraw writes it as one run. The token reaches the terminal within 1 s
  of the copy exiting. Five copies at irregular intervals; each delay is recorded for
  PR6. Then `q` exits 0, and the output after the last draw leaves the alternate screen.
  (It does not end there: the terminal, dropped after `ratatui::restore`, shows the
  cursor last.)
- **A16 the list's reads do not pile up**, on A11's pseudo-terminal, with the test
  variables. It is ignored because it takes under a minute, and the gate runs it with the
  other ignored tests of that file, `cargo test --test list -- --ignored`. One fixture
  record holds a short text T, and the pasteboard does not hold T when the list opens.
  Twenty-five times, the test's writer puts T on the named pasteboard, and within 2 s the
  output after that write holds `●`, the mark landing on T's row; a round where it does
  not fails the test. Then it puts a distinct 4 MB
  text that no record holds and waits 1.1 s: the first check falls within 500 ms of the
  write, and if it lands between the writer's clear and its set, §2.11's second read
  takes the text at the next check, so every round's text is read. The child's resident
  size, read with `ps -o rss=`, grows by less than 40 MB from after the fifth round to
  after the twenty-fifth. Kept reads would add 80 MB over those twenty rounds; §2.11
  records the measurement this bound rests on.

Also, as for Phase 1: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`
and `cargo build --release` pass, and the `git grep --untracked` check finds
`generalPasteboard` exactly once in `src/` and none of the three names in `tests/`. The
debug binary's `qipi --version` prints exactly `qipi 0.2.0`.

*M — by hand, run by the owner after installing the release build, on their own clipboard
and records. No agent session runs it:*

- **M3** — Open `qipi` in one terminal. From another terminal, run `qipi copy` on a file
  of the owner's choosing. With no key pressed in the list, the new record's row appears
  at the top with the mark, and the mark leaves any row whose text differs. Quit with `q`.
  Note whether macOS showed any pasteboard privacy alert, while the list was open or at
  the copy.

**Why one manual step (decision, recorded: owner, 2026-12-10).** A11 drives the real
terminal handling, which Phase 1 left to M1, but only on test targets, where a named
pasteboard always allows access. The one call new to the general pasteboard,
`changeCount`, and the reads that follow each change, are exercised only on the owner's
clipboard. M3 answers OQ-6 for the general clipboard. It reads the owner's real clipboard
and records, so it is the owner's step and never a worker's.

*Measurements:* PR7's cost per check and PR8, by ignored unit tests on temporary records,
with `cargo test --release --bins -- --ignored` as for PR5; PR7's check uses a named
pasteboard. PR7's 30 idle seconds, by an ignored variant of A11 that reads the process's
CPU time before and after; the plan picks the reading. It runs the debug binary, so the
figure is an upper bound for a release build.

**Close-out.**

- **Rules.**
  - `rules/clipboard.md` gains the change count, the autorelease pool and what
    `MemClipboard` can now do, within its cap of 40 (34 now), condensing what it says
    already where it must. If it still does not fit, the cap becomes 45 and the close-out
    commit says why.
  - `rules/records.md` gains the file name a loaded record carries, within its cap of 40
    (39 now).
  - `rules/watch.md`, new: source `src/watch.rs`, cap 30.
  - `rules/list.md` is at 50 of 50, and the live loop adds to it, so it splits along its
    `covers`. `rules/list.md` keeps state, keys, mark, put-back, the loop and the reload,
    cap 50. A new `rules/list-draw.md` takes rows, footer, preview, placeholders and local
    time, cap 40. Both declare `src/list.rs`.
  - `rules/main.md` gains at most one line, within its cap of 35 (34 now).
  - `rules/copy.md` (40 of 40) and `rules/targets.md` do not change, because neither
    source does.
  - Then `spec-lint --write-index`.
- **README.** The list updates while it is open, and the mark is live. Install becomes
  `cargo install --locked --path .`, so an install builds against the `Cargo.lock` the
  gate ran against.
- **`CLAUDE.md`:** no change. The workflow and the observable are the same.
- **This spec.** Each prediction's outcome and M3's result in a dated
  `## 6. Phase 2 outcomes` note appended at the end, OQ-6 answered from M3, and Phase 2's
  `shipped` date.
- **Commit plan** in the phase's plan: one push.

### Phase 3 — qipi --follow

*Produces the observable: no.* It draws nothing and puts nothing back. It is an interface,
and its consumer, a panel program, lives outside this repository and does not read it yet
(OQ-7). It is built anyway because the owner decided it on 2026-12-10, and for this
reason: a loss is only undone if the user notices it, and a panel beside the agent
sessions shows the mark leave a prompt as soon as another copy lands, which is the
moment to open `qipi`. A panel program that reads `oko --follow` already exists, so the
consumer is concrete. The risk is the one the methodology names, an interface nothing
reads. The phase is kept small for that reason: it reuses Phase 2's check, keeps only
what §2.12's loop lists, and its gate reads the stream as a consumer would.

**It is built right after Phase 2**, not held until a panel reads it (decision, recorded:
owner, 2026-12-10). The dependency runs the other way: the panel's side waits on the
stream.

**Scope.** §2.12, and nothing else. Not in it: putting back from a panel, the unpasted
mark, deleting records (OQ-4), anything in the panel's repository.

- `src/main.rs`: `--follow` becomes an accepted form; after `resolve` it dispatches to the
  follow command. `src/main.rs:parse`'s table test moves `--follow` from the usage errors
  to the accepted forms, and keeps `--follow` with anything after it as a usage error.
  `src/main.rs:USAGE`, which `--help` prints, gains the form.
- `Cargo.toml`: `version = "0.3.0"` (decision, recorded: owner, 2026-12-10; §2.12), with
  the package's entry in `Cargo.lock`. The pool around the pasteboard's calls is Phase 2's
  (§2.11); this phase relies on it and does not touch `src/clipboard.rs`.
- `src/follow.rs`, new:
  - the line, built by a pure function from the loaded records with their names and the
    clipboard's bytes;
  - the header;
  - the loop: Phase 2's check, then rebuild, and write if the line differs; the
    keepalive, with the loop sleeping until the earlier of the next check and the
    keepalive's deadline; the three ends (§2.12).
- The mark: the line uses the same byte equality as `src/list.rs:refresh_mark`. The plan
  may move it into one function that both call.
- `tests/follow.rs`, new: A13 to A15. The child's stdout is a pipe the test reads only
  after `libc::poll` on its descriptor says it is readable, with a timeout, keeping its
  own line buffer, so that no read blocks past a deadline. The test ends the stream by
  dropping its end of the pipe. stderr is read after the child exits.

**Predictions**, written before any build.

- **PR9 — the first line is quick and small.** With 1,000 records of 16 KB each, in the
  release profile: loading, marking and building the first line takes under 150 ms. The
  line is under 16 KB for 50 rows whose `cwd` and `file` are at most 80 bytes each.
- **PR10 — a copy reaches the stream within 600 ms.** From `qipi copy` exiting to the
  line that holds its row: under 600 ms, one check period plus a reload. One copy, so one
  sample, and no average is predicted.
- **PR11 — an idle stream writes nothing but keepalives.** Over 60 s with nothing changed:
  zero JSON lines, 12 blank lines give or take one, and under 60 ms of CPU time, which is
  PR7's 0.1% of one core over 60 s.
- **PR12 — closing the reader ends the stream.** The process exits 0 within 5.5 s of its
  reader closing the pipe.

**Exit gate.** A12 to A15 pass, A1 to A11 and A16 still pass, PR9 to PR12's
measurements are recorded, and M4 passes.

*A — automated, in `cargo test`, never touching the real clipboard or records:*

- **A12 the line**, unit tests on the pure function:
  - the header's exact form, with the version from `Cargo.toml`;
  - the keys of a row in §2.12's order, and no others;
  - 60 records give 50 rows, newest first, and `total` 60; no records give
    `{"rows":[],"total":0}`;
  - `on_clipboard` on every record whose text matches, two with the same text included,
    and on none when nothing matches;
  - a `cwd` holding a quote, a backslash, a newline and ESC is escaped and parses back
    equal;
  - a line built from records whose texts are known holds none of those texts and no
    `session_id` key.
- **A13 the stream**, at binary level: the debug binary with the test variables, stdout a
  pipe, stdin null, fixture records.
  - The header comes first, then a snapshot of the fixture records without anything being
    asked.
  - `qipi copy` with the same variables: within 1 s a line arrives whose first row is that
    record, with `on_clipboard` true on it and on no row with other text.
  - The test's own writer puts other bytes on the pasteboard: within 1 s, a line with
    every `on_clipboard` false.
  - It puts yet other bytes: the count changes but the line would not, so no JSON line
    arrives in the next 2 s.
  - 11 s with nothing changed: no JSON line, and two blank lines.
  - The test closes its end of the pipe: the process exits 0 within 6 s.
  - stderr is empty.
- **A14 the other ends.** `qipi --follow extra` exits 2. With a regular file where the
  records directory should be: exit 1, stdout empty, one line on stderr. With the
  directory replaced by a regular file mid-stream, removed and then the file created:
  exit 1 and one line on stderr. Every stdout line after the last snapshot of the
  fixture records is blank or `{"rows":[],"total":0}`, which a check landing between the
  removal and the creation writes.
- **A15 reads do not pile up**, at binary level, ignored because it takes under a
  minute, and run by the gate with `cargo test --test follow -- --ignored`. One fixture
  record holds a short text T. Twenty-five times, the test's writer puts T on the
  pasteboard and waits for a line with T's row marked, then puts a distinct 4 MB text
  that no record holds, waits for a line with no row marked, and waits 600 ms more. A
  check that lands between the writer's clear and its set writes that line before the
  text arrives; the wait lets §2.11's second read take the 4 MB text before the next
  round writes T, so every round's text is read. The child's resident size, read with
  `ps -o rss=`, grows by less than 40 MB from after the fifth round to after the
  twenty-fifth. Kept reads would add 80 MB over those twenty rounds; §2.11 records the
  measurement this bound rests on.

Also the same `fmt`, `clippy` and `git grep` checks as Phase 2; the release build runs as
`cargo build --release --locked`, so a `Cargo.lock` left at the old version fails it; and
the debug binary's `qipi --version` prints exactly `qipi 0.3.0`.

*M — by hand, run by the owner after installing the release build, on their own clipboard
and records. No agent session runs it:*

- **M4** — Run `qipi --follow` in a terminal and note its resident size with
  `ps -o rss=`. ~~Leave it running through an hour or more of ordinary work, with ⌘C in
  other applications and at least one `qipi copy`.~~ Leave it running for a few minutes,
  with a ⌘C in another application and at least one `qipi copy`. It passes when a line
  holding the new record's row, marked, arrived after the `qipi copy`; a line with that
  mark off arrived after a later ⌘C of other text; nothing but the header, snapshots and
  blank lines was written; and the process was still running at the end. Then quit with
  Ctrl-C. Record any pasteboard privacy alert and the application it named, and the
  resident size at the end. That size is a note, not a pass mark: ordinary copies are too
  small for A15's bound to show.

  > **Updated 2026-12-10 — M4 cut from an hour or more to a few minutes, before it ran**
  > (decision, recorded: owner, 2026-12-10). An hour-long manual gate costs too much of
  > the owner's time, and A15 already covers memory over a long run, on a test
  > pasteboard. What a short run cannot see is a privacy alert that appears only after
  > long running: that stays open in OQ-6 and is watched in normal use.

**Why one manual step (decision, recorded: review, 2026-12-10).** M3 runs the list for a
few minutes, with one `qipi copy` and no copy from another application, and never runs
`--follow`. What a stream adds is duration on the general pasteboard: hours of reads,
after copies made in every application. A15 covers what a worker can check of that, the
memory those reads would leave behind, on a test pasteboard. ~~Whether an alert appears
over that duration can only be seen on the owner's clipboard, so M4 is the owner's step
and never a worker's. It answers OQ-6 for the stream.~~

> **Updated 2026-12-10 (decision, recorded: owner) —** M4 runs for a few minutes, not over
> that duration. Whether an alert appears for the stream at all can only be seen on the
> owner's clipboard, so M4 is still the owner's step and never a worker's, and it answers
> OQ-6 for the stream over a short run. An alert that appears only after hours of reads
> stays open in OQ-6, watched in normal use.

*Measurements:* PR9, by an ignored unit test in the release profile as for PR8. PR10, from
A13's copy. PR11, by an ignored variant of A13 that waits 60 s, counts both kinds of
line, and reads the child's CPU time before and after as PR7's variant of A11 does. It
runs the debug binary, so the figure is an upper bound for a release build. PR12, from
A13's last step.

**Close-out.**

- **Rules.**
  - `rules/follow.md`, new: sources `src/follow.rs` and `src/main.rs`, since the form and
    the ends before the first line are in `main.rs`; cap 60. It is the stream's contract,
    which a consumer is pointed at: the probe and the version the stream starts at,
    header, line, what is left out and why, quietness, keepalive, the three ends.
  - `rules/main.md` gains the form, where it dispatches, and its exit codes. At 34 or 35
    of 35 after Phase 2, its cap becomes 45. It covers the wiring of every command, and
    the command line gains one; ten lines is that command's form, order and ends, at the
    density of the other two.
  - `rules/watch.md` changes only if the stream needed something new from the check. The
    two list rules change only if the plan moves the mark into a shared function, and
    then only where they cite it. `rules/copy.md`, `rules/targets.md`, `rules/records.md`
    and `rules/clipboard.md` do not change.
  - Then `spec-lint --write-index`.
- **README.** A section on reading the records from another program: the probe and that
  the stream exists from 0.3.0, the command, the header and a line, that the text is not
  in it, and a pointer to `rules/follow.md`.
- **`CLAUDE.md`:** no change.
- **This spec.** Outcomes in a dated `## 7. Phase 3 outcomes` note, M4's result, OQ-6
  answered for the stream from M4, and Phase 3's `shipped` date. OQ-7 stays open: it is
  the panel project's question.
- **Commit plan** in the phase's plan: one push.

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

## 6. Phase 2 outcomes (2026-12-10)

Appended at close-out. The sections above stay as reviewed. Built on branch `qp-001-p2`.

**Predictions**

- **PR6 — held.** Predicted: never over 600 ms, and 250 ms on average, give or take
  150 ms. Measured in A11, from `qipi copy` exiting to the new row reaching the
  pseudo-terminal: 336.1, 111.5, 374.5, 89.8 and 263.4 ms; mean 235.1 ms, at most
  374.5 ms.
- **PR7 — held.** Predicted: an unchanged check under 100 µs on average, and under 30 ms
  of CPU over 30 idle seconds.
  - Per check: 2.1 µs on average over 1,000 checks, in the release profile, on a named
    pasteboard, with 1,000 records in the directory.
  - Over 30 idle seconds: 13.40 ms of CPU. It was read with `proc_pid_rusage`
    (`RUSAGE_INFO_V2`, user plus system time, converted with the Mach timebase), and
    `ps -o time=` read 0:00.01 before and 0:00.02 after, which agrees. The child was the
    debug binary, so the figure is an upper bound for a release build. Nothing was
    written to the terminal in those 30 s.
- **PR8 — held.** Predicted: under 150 ms for a reload after one new record, with the
  mark and one draw, and under 5 ms for a clipboard change alone. Measured with 1,000
  records of 16,384 bytes, five runs each:
  - reload, mark and draw: 32.90, 22.99, 25.45, 16.34 and 17.40 ms;
  - mark and draw alone: 0.75, 0.74, 0.71, 0.71 and 0.70 ms.
- **PR5, re-run** on the Phase 2 code: 28.1, 21.7, 19.9, 25.0 and 26.3 ms, still under
  its 200 ms.

**Gates**

- **A9 to A11 pass, and A1 to A8 still pass**, in `cargo test`: 49 unit tests and 16
  binary-level tests (14 in `tests/copy.rs`; A3 and A11 in `tests/list.rs`).
  - A9 is eight tests of the check in `src/watch.rs` and eleven of the list in
    `src/list.rs`.
  - A10 is one test of the loop on a scripted event source and clocks.
  - A11 ran five copies on a 120×40 pseudo-terminal; each reached it within 1 s.
- **A16 passes.** The child's resident size was 30,320 KB after round 5 and 30,416 KB
  after round 25: a growth of 96 KB, against a bound of 40 MB. Every round's mark landed
  within 2 s.
- **The other checks pass:**
  - `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`;
  - `cargo build --release`, and `cargo build --release --locked`, with `Cargo.lock`
    moved to 0.2.0 in the same commit as `Cargo.toml`;
  - `generalPasteboard` occurs exactly once in `src/`, and none of the three names
    occurs in `tests/`;
  - the debug binary's `qipi --version` printed exactly `qipi 0.2.0`;
  - `publish = false` is still set.
- **M3 passed**, run by the owner on 2026-12-10, after installing 0.2.0 from the branch
  with `cargo install --locked`; `qipi --version` printed `qipi 0.2.0`:
  - with `qipi` open in one terminal and no key pressed, a `qipi copy` from another
    terminal put the new row at the top, with the mark;
  - the mark left the other rows;
  - `q` quit;
  - no pasteboard privacy alert appeared, while the list was open or at the copy
    (OQ-6).

**The build is two commits, not three.** The plan named three: the clipboard first, then
the live list, then the pseudo-terminal tests. The clipboard commit alone would have
added `change_count` with nothing calling it, and `cargo clippy -- -D warnings` fails on
unused code, so it was folded into the live list's commit. Each of the two builds,
passes clippy and passes `cargo test` on its own.

**Behaviour the spec does not spell out**, as built:

- A key's own read of the clipboard does not cancel a second read that is pending (R3-1,
  left to the plan). It costs at most one read.
- When a check redraws (`src/list.rs:apply`): the first read after the count moved
  always redraws, even when no row's mark changes; a second read redraws only when the
  mark it computes changed; a change of local date redraws; a reload redraws as §2.11
  says, and also when a failure message appears, changes or goes.
- The list redraws after every terminal event, not only after a key or a resize.
- A failed reload says " the records could not be reloaded: " and the error, in the
  status line beside put-back's own message rather than in place of it.
- The check's three outcomes are `src/watch.rs:Data`: `Unread`, `NoText` and `Bytes`. The
  enum is not named `Read` because clippy refuses a variant, `NotRead`, that ends with
  its enum's name.
- `src/copy.rs` changed by one line of test code: its test helper takes the record out
  of `src/records.rs:Named`, now that a loaded record carries its file name. The copy
  flow is unchanged, and so is `rules/copy.md`.

## 7. Phase 3 outcomes (2026-12-10)

Appended at close-out. The sections above stay as reviewed, except the owner's dated
changes to M4 and OQ-6, struck through beside their replacements. Built on branch
`qp-001-p3`.

**Predictions**

- **PR9 — held.** Predicted: under 150 ms to load, mark and build the first line, and a
  line under 16 KB. Measured with 1,000 records of 16,384 bytes whose `cwd` and `file` are
  80 bytes each, five runs in the release profile: 100.93, 27.00, 18.25, 18.15 and
  18.53 ms. The line was 13,972 bytes for 50 rows.
- **PR10 — held.** Predicted: under 600 ms. Measured in A13, from `qipi copy` exiting to
  the line holding its row: 494.6 ms, one sample.
- **PR11 — held.** Predicted: over 60 idle seconds, no JSON line, 12 blank lines give or
  take one, and under 60 ms of CPU.
  - Lines: 0 JSON lines and 12 blank lines.
  - CPU: 20.22 ms, read with `proc_pid_rusage` as for PR7. `ps -o time=` read 0:00.01
    before and 0:00.03 after, which agrees.
  - The child was the debug binary, so the figure is an upper bound for a release build.
- **PR12 — held.** Predicted: exit 0 within 5.5 s of the reader closing the pipe.
  Measured in A13: 2,014.9 ms. The sample is not the worst case. A13 closes the pipe
  about 3 s before the next keepalive is due, and that write is what notices the reader
  has gone. The worst case is close to 5 s.
- **Re-runs** on the Phase 3 code, all still within their predictions:
  - PR5: 85.5, 14.7, 13.6, 13.9 and 14.1 ms, under its 200 ms;
  - PR7: 4.4 µs per unchanged check on average, under 100 µs. An idle list used
    11.60 ms of CPU in 30 s, under 30 ms; `ps -o time=` read 0:00.02 before and 0:00.03
    after;
  - PR8: a reload with the mark and one draw took 23.95, 22.67, 36.78, 25.28 and
    18.80 ms, under 150 ms. The mark and one draw alone took 0.73, 0.74, 0.76, 0.69 and
    0.74 ms, under 5 ms.

**Gates**

- **A12 to A14 pass, and A1 to A11 still pass**, in `cargo test`: 58 unit tests and 21
  binary-level tests (14 in `tests/copy.rs`, 2 in `tests/list.rs`, 5 in
  `tests/follow.rs`).
  - A12 is eight tests of the header and the line in `src/follow.rs`.
  - A13 is one test that runs every step in order.
  - A14 is four tests: the three ends the spec names, and a refusal (below).
- **A15 passes.** The child's resident size was 25,120 KB after round 5 and 25,248 KB
  after round 25: a growth of 128 KB, against a bound of 40 MB. In every round, both
  lines arrived within 2 s.
- **A16 still passes.** 30,480 KB after round 5 and 30,560 KB after round 25: a growth of
  80 KB, against a bound of 40 MB.
- **The other checks pass:**
  - `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`;
  - `cargo build --release --locked`, with `Cargo.lock` moved to 0.3.0 in the same commit
    as `Cargo.toml`;
  - `generalPasteboard` occurs exactly once in `src/`, and none of the three names
    occurs in `tests/`;
  - the debug binary's `qipi --version` printed exactly `qipi 0.3.0`, and `--help` shows
    the new form;
  - `publish = false` is still set.
- **M4 passed, as cut**, run by the owner on 2026-12-10. 0.3.0 was installed from the
  branch with `cargo install --locked --path .`, and `qipi --version` printed
  `qipi 0.3.0`.
  - `qipi --follow` ran piped through `tee` into a log outside the repository, from
    10:40:53 UTC. There was one `qipi copy` at 10:41:06 UTC, then a ⌘C of a word in
    another application.
  - The log held one header, `{"qipi":"0.3.0","schema":1}`, four snapshots and eight
    blank lines, and nothing else. Every non-blank line parsed. Each snapshot had 50
    rows. In order:
    1. total 75, the newest row marked: the clipboard held that record's bytes at the
       start;
    2. total 75, no row marked, after a ⌘C before the copy;
    3. total 76, the new record first and marked, and 2 rows marked, because an older
       record holds the same bytes;
    4. total 76, no row marked, after the ⌘C.
  - The process was still running at 10:41:47 UTC, and was then quit with Ctrl-C.
  - Resident size: 17,024 KB at 10 s and 17,888 KB at 36 s. This is a note, not a pass
    mark.
  - No pasteboard privacy alert appeared, on macOS 26.6.2 (25G83) (OQ-6).
- **M4 was cut before it ran** (decision, recorded: owner, 2026-12-10).
  - The spec asked for an hour or more. The owner cut it to a few minutes, because an
    hour-long manual gate costs too much of the owner's time, and A15 already covers
    memory over a long run on a test pasteboard.
  - What the short run cannot see, an alert that appears only after long running, stays
    open in OQ-6 and is watched in normal use.
  - The old wording is struck through beside the new under M4, in "Why one manual step"
    and in OQ-6. §2.12's design text about hours of running is unchanged.

**The build is two commits**, as the plan named, and the close-out is a third.
- The first is the feature, with A12 and PR9.
- The second is the binary-level tests, A13 to A15 and PR11, with the harness they share
  with `tests/list.rs`.

The split keeps the feature whole in one commit, and the test-only change to
`tests/list.rs` beside the tests that need it. Each builds, passes clippy and passes
`cargo test` on its own.

**Behaviour the spec does not spell out**, as built:

- **A failed write to stdout other than a broken pipe** ends the stream as end 2 does:
  one line on stderr, "cannot write the stream: …", and exit 1 (`src/follow.rs:send`). A
  broken pipe is end 1, exit 0. A unit test covers both.
- **The mark's byte equality is one function**, `src/list.rs:on_clipboard`, called by the
  list and by the line. That is the option Phase 3's scope left to the plan.
- **`src/records.rs:COPIED_AT` became `pub(crate)`**, so that a row formats `copied_at`
  as `qipi copy` writes it. That is the only change to `src/records.rs`, and
  `rules/records.md` is unchanged.
- **The first check after the opening is due 500 ms after the first snapshot is
  written**, not 500 ms after the opening check ran.
- **The test helpers moved:**
  - `World::copy` moved from `tests/list.rs` to `tests/common/mod.rs`.
  - The resident-size and CPU-time readers there became free functions, which the
    pseudo-terminal harness and `tests/follow.rs` share.
  - `tests/common/mod.rs` gained the stream harness, `stream::Stream`.
- **A14 has a fourth case** beyond the spec's three: the debug binary with both test
  variables removed ends before the first line, with exit 1, stdout empty and one line on
  stderr naming a variable.
- **Counts:** 58 unit tests, plus 4 ignored measurements (PR5, PR7, PR8, PR9). 21
  binary-level tests, plus 4 ignored ones: A15 and PR11 in `tests/follow.rs`, and A16 and
  PR7's idle run in `tests/list.rs`.
