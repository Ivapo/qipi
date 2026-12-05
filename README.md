# qipi

**No code exists yet.** This repository holds the design. What follows is what qipi will
do, not what it does.

## The problem

The macOS clipboard holds one thing at a time. When agent sessions put prompts there for
you to paste, any later copy, theirs or yours, wipes out one you were still going to use.

## What qipi will do

Whoever would have run `pbcopy < file` runs `qipi copy <file>` instead:

```
qipi copy notes/review-the-parser.txt    # copies the file, verifies it, remembers it
qipi                                     # shows what has been copied
```

The list shows the newest copy first, with where each one came from:

```
   web-shop     next-step.txt           16:01   ● on clipboard
 > api-server   review-the-parser.txt   15:40

 enter copy again    p preview    q quit
```

Select the prompt you lost and press Enter. The clipboard holds it again, byte for byte.

- **macOS only.** Written in Rust with Ratatui.
- **Nothing runs in the background.** Only what goes through `qipi copy` is recorded.
  Your own ⌘C copies are not, and neither is a plain `pbcopy`.
- **Text files only.** The file must be valid UTF-8. Piped input is not accepted.
- **Records hold the full text of every prompt.** They will live in
  `~/Library/Application Support/qipi/`, readable by your user account only, unencrypted,
  and kept until you delete them.

Later, and not part of the first version: a mark for prompts you have not pasted yet,
`qipi --follow`, and a panel that reads it.

## Install

Nothing to install yet, and nothing is on crates.io. The crate will be `qipi-cli`, because
the name `qipi` there belongs to an unrelated project; the command is `qipi`.

## The name

From Quechua *q'ipi*: the bundle carried on one's back.

## Design

Specs are in [`specs/`](specs/INDEX.md). The first is
[qp-001](specs/copy_and_list_spec.md), still a draft.

## License

[MIT](LICENSE).
