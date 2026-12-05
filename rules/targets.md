---
title: targets
sources:
  - src/targets.rs
covers: >
  how a run picks its pasteboard and records directory from QIPI_PASTEBOARD, QIPI_HOME
  and HOME, in each build kind, and what it refuses
max_lines: 40
generated: 2026-12-05
---

# Targets

`src/targets.rs:resolve` is a pure function. It takes an environment map and a build kind,
and returns the targets (pasteboard and records directory) or a refusal.
`src/main.rs:run` calls it with the process environment after parsing the arguments and
before reading any file.

**Build kind** (`src/targets.rs:BuildKind`). The kind is `Debug` when the code is compiled
with debug assertions or for a test, `cfg(any(test, debug_assertions))`; otherwise it is
`Release`. A `cargo test --release` run is therefore still debug kind.

A variable counts as set when it is present, even if empty.

**Release kind**
- `QIPI_PASTEBOARD` or `QIPI_HOME` set is a refusal.
- Otherwise the targets are the general pasteboard and
  `$HOME/Library/Application Support/qipi/records`.

**Debug kind:** both variables must be set and non-empty.
- `QIPI_PASTEBOARD` must be valid UTF-8 and begin with `qipi-test-`
  (`src/targets.rs:TEST_PREFIX`), which also rules out the general pasteboard.
- `QIPI_HOME` must be absolute, must have no `..` component, and must not be, or lie under,
  the default directory. Records then go to `$QIPI_HOME/records`.

**HOME** (`src/targets.rs:default_dir`). If `HOME` is unset, empty or relative, the run is
refused wherever the default directory is needed: always in release kind, and in debug
kind for the comparison.

**Comparison** (`src/targets.rs:is_or_under`). Paths are compared component by component,
each lowercased, because APFS volumes usually ignore case. The record-write guard
(`rules/records.md`) reuses it together with `src/targets.rs:has_parent_component`.

**Refusal** (`src/targets.rs:Refusal`). The message names the variable. `main` prints it
after `qipi: ` and exits 1, before any file, pasteboard or record is touched.

**Tests:** A6's table tests in `src/targets.rs`, one for each build kind, use invented
`HOME` values.
