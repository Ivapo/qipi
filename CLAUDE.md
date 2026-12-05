# Qipi

From Quechua *q'ipi*, the bundle carried on one's back. It keeps the prompts copied through
it, so that one lost from the macOS clipboard can be put back.

## This repository is public

It holds for every file and every commit message, in drafting, review and build sessions
alike. Notes and conversations that feed this project are private input: write what they
decide, never copy them in. Never carry over:

- names of files or drafts taken from real use;
- names of the owner's other projects, or of their folders. The only one to name is oko;
- anything about session logs, or counts taken from them;
- real paths into the owner's folders. The methodology path under "Development flow" is
  the one exception;
- real prompt text, qipi records, or session id values read from the environment. (The
  `Claude-Session` commit trailer is ordinary attribution, not one of these.)

Examples use invented names. Describe the users generically: agent sessions that put
prompts on the clipboard. Before a push, search the tracked files and the commit messages
being pushed for all of the above and show the owner the result. The search terms are
private too, so they are not stored here.

## The real clipboard and records are off limits

No test and no session working on this repository writes to the owner's clipboard or touches
their qipi records, and that includes running `pbcopy` or a release build of qipi. Tests use the substitutes
`specs/copy_and_list_spec.md` §2.9 defines. A gate step that needs the real clipboard is
run by the owner by hand.

**Nothing is published to crates.io without the owner's explicit yes.**

## Development flow

This repo is developed spec-driven. Two artifacts, one job each:

- **`specs/<name>_spec.md`** — why we decided something, and the plan. Append-only once
  `accepted`; it does not track the code and may drift from it.
- **`rules/<subsystem>.md`** — what is true right now. It **does** track the code, and is
  corrected against its own sources rather than rewritten from scratch — freely, with no
  dated note. Each one declares its own `sources`, `covers` and `max_lines`.

The methodology is `/Users/ivapo/dev/main/spec-driven-dev/spec-authoring.md` — the
frontmatter schema, the phase gate, the review loop; section references below (`§3`,
`§6.1`) resolve against that file. Spec ids are `qp-NNN`, allocated as
`max(existing) + 1` and never reused.

**The observable this project produces is: an overwritten prompt is back on the clipboard,
byte for byte, picked from a list that shows where it came from.** Every phase says whether
it produces one; a phase that does not is argued for explicitly.

**Before drafting or changing a spec, read `specs/INDEX.md`. Before changing a
subsystem, read `rules/INDEX.md`.** Both are generated from frontmatter by
`spec-lint --write-index` — never hand-edit them.

**A phase is not cleared to build until its own review round has converged** — that is
`reviewed` on the phase, not `status` on the document. Run `/review-spec <spec> --phase N`.

**When a conversation settles on a feature, work §6.1's ordered test before assuming a new
document.** Step 0 asks whether a decision changed at all; step 2 — append a phase to the
spec that owns the subject — is the commonest real answer, and the one a fresh context is
least likely to reach for.

**"Implement Phase N of `specs/X`" carries two standing plan steps and a close-out** (§3).
The plan states a **commit plan** — a phase is one plan, one push, and as many commits as
the work wants — and a **reconciliation step** naming which `rules/` files, which
user-facing documentation and which stanza the phase changes, or "none needed" with a
reason. When the exit gate passes, **write that phase's `shipped` date** into `phases[]`:
`/review-spec` owns `reviewed`, and nothing else owns `shipped`.

**The linter is not on `PATH`, so no git hooks were installed.** It is `bin/spec-lint` in
the directory that holds the methodology file; run it by path against this repo's root
before committing spec or rule changes.
