---
title: records
sources:
  - src/records.rs
covers: >
  the record file format and name, how a record is written (modes, temporary name, the
  debug-kind guard), and how records are loaded, skipped and ordered
max_lines: 40
generated: 2026-12-10
---

# Records

Each `qipi copy` writes one JSON file. qipi never deletes a record.

**Format** (`src/records.rs:RecordFile`). The fields, in order:

| Field | Content |
|---|---|
| `version` | `1` (`src/records.rs:VERSION`) |
| `copied_at` | UTC with a six-digit fraction, e.g. `2026-12-05T15:40:12.123456Z` (`src/records.rs:COPIED_AT`) |
| `cwd` | the working directory |
| `session_id` | a string or null |
| `file` | the copied file's path |
| `text` | the copied text |

**Name:** `YYYYMMDDTHHMMSS.ffffffZ-<pid>.json`, same instant (`src/records.rs:FILE_STAMP`).

**Write** (`src/records.rs:write`), in this order:
1. **Guard.** In a debug-kind build, the function panics when
   `src/records.rs:forbidden_dir` holds for the directory and the process's `HOME`. That
   predicate is pure. It holds when `HOME` is unset, empty or relative; when the
   directory is relative or has a `..` component; or when the directory is, or lies
   under, `$HOME/Library/Application Support/qipi`, compared as `rules/targets.md`
   describes.
2. **Directory.** `create_dir_all`, then mode 0700 set explicitly on every write.
3. **Temporary file.** `.tmp-<name>` is created with `create_new`, given mode 0600 and
   then 0600 again explicitly, so the umask plays no part.
4. **Finish.** The JSON is written and synced, then the file is renamed to `<name>`. On
   any error the temporary file is removed.

**Load** (`src/records.rs:load`)
- A missing directory gives an empty list.
- Only `*.json` names not starting with `.` are read, so temporary files are ignored.
- A file that cannot be read or parsed, carries another version, or has a time that will
  not parse is counted in `skipped` (`src/records.rs:parse`).
- Records come back newest first by `copied_at`; on a tie, by file name, descending.
  Each carries its file name (`src/records.rs:Named`), the record's identity.

**Tests:** A6's guard table and a round trip in `src/records.rs`; modes in A2.
