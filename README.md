# qipi

The macOS clipboard holds one thing at a time. When agent sessions put prompts there for
you to paste, any later copy, theirs or yours, wipes out one you were still going to use.
qipi keeps every prompt copied through it, so a lost one can be put back.

## What it does

Whoever would have run `pbcopy < file` runs `qipi copy <file>` instead:

```
qipi copy notes/review-the-parser.txt    # copies the file, checks it, records it
qipi                                     # lists what has been copied
```

`qipi copy <file>` puts the file's bytes on the clipboard, reads them back to check that
they arrived intact, and records the copy with the directory it was run from. It exits 0
only when the check passed and the record was written. The record is kept even when the
check fails, so the text can still be put back.

`qipi` lists the records, newest first, with where each one came from:

```
   web-shop     next-step.txt           16:01   ● on clipboard
 > api-server   review-the-parser.txt   15:40

 enter copy again    ↑↓ jk move    p preview    q quit
```

| Key | Effect |
|---|---|
| ↑ ↓, k j | move the selection; in the preview, scroll |
| Enter | put the selected prompt back on the clipboard |
| p | open or close the preview: directory, file, time, session and the full text |
| q, Ctrl-C | quit |

Select the prompt you lost and press Enter. The clipboard holds it again, byte for byte.
`● on clipboard` marks every record whose text is on the clipboard right now.

The list updates while it is open, with no key to press. A prompt copied a moment ago
shows up as the top row, and the mark follows the clipboard: when anything else is
copied, in any application, the mark moves or goes within about half a second.

- **macOS only.** Written in Rust with Ratatui. The clipboard is used through
  `NSPasteboard` directly, so the locale does not matter.
- **Nothing runs in the background.** Only what goes through `qipi copy` is recorded.
  Your own ⌘C copies are not, and neither is a plain `pbcopy`.
- **Text files only.** The file must be valid UTF-8 and not empty. Piped input is not
  accepted.

## Records

Records live in `~/Library/Application Support/qipi/records/`, one JSON file per copy.
Each holds the full text, the working directory, the file's path, the time, and the
agent session's id when one is set. The directory is readable by your user account only
(mode 0700, files 0600). That keeps out other accounts, not other programs running as
you, and records are not encrypted.

**qipi never deletes a record.** It has no delete command. Removing records is up to you.

## Install

qipi is not on crates.io. Build it from a clone of this repository, with a Rust toolchain
installed:

```
cargo install --locked --path .
```

That installs the `qipi` command, built against the `Cargo.lock` the tests ran against.
The crate is named `qipi-cli`, because the name `qipi` on crates.io belongs to an
unrelated project.

## Development

`cargo test` never touches your clipboard or your records. A debug build needs
`QIPI_PASTEBOARD` set to a pasteboard named `qipi-test-…`, and `QIPI_HOME` set to a
directory of its own. An installed release build refuses both variables.

## The name

From Quechua *q'ipi*: the bundle carried on one's back.

## Design

Specs are in [`specs/`](specs/INDEX.md). The first is
[qp-001](specs/copy_and_list_spec.md), whose Phases 1 and 2 are what is built here. What
the code does now is described in [`rules/`](rules/INDEX.md).

## License

[MIT](LICENSE).
