//! Which clipboard and which records directory a run uses (qp-001 §2.9).
//!
//! Two test seams, `QIPI_PASTEBOARD` and `QIPI_HOME`, fail closed in both directions: a
//! debug-kind build requires both, a release-kind build refuses either.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};

pub const PASTEBOARD_VAR: &str = "QIPI_PASTEBOARD";
pub const HOME_VAR: &str = "QIPI_HOME";
/// Every test pasteboard's name begins with this, which also keeps out the general one.
pub const TEST_PREFIX: &str = "qipi-test-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildKind {
    /// Compiled with debug assertions, or for a test: both seams are required.
    Debug,
    /// Neither: both seams are refused.
    Release,
}

impl BuildKind {
    /// Test code counts as debug kind, so a `--release` test run keeps every guard.
    pub fn current() -> Self {
        if cfg!(any(test, debug_assertions)) {
            BuildKind::Debug
        } else {
            BuildKind::Release
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteboardTarget {
    General,
    Named(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Targets {
    pub pasteboard: PasteboardTarget,
    pub records_dir: PathBuf,
}

/// Why a run was refused. It names the variable; `main` exits 1 with it.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn refuse(message: impl Into<String>) -> Refusal {
    Refusal(message.into())
}

/// `$HOME/Library/Application Support/qipi`, the directory a release build keeps its
/// records under. `HOME` unset, empty or relative is a refusal.
pub fn default_dir(home: Option<&OsStr>) -> Result<PathBuf, Refusal> {
    match home {
        None => Err(refuse("HOME is not set")),
        Some(h) if h.is_empty() => Err(refuse("HOME is empty")),
        Some(h) if !Path::new(h).is_absolute() => Err(refuse("HOME is not an absolute path")),
        Some(h) => Ok(Path::new(h).join("Library/Application Support/qipi")),
    }
}

/// Whether `dir` is `base` or lies under it, compared by path components and ignoring
/// case, since APFS volumes usually ignore it.
pub fn is_or_under(dir: &Path, base: &Path) -> bool {
    fn folded(path: &Path) -> Vec<String> {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    }
    let dir = folded(dir);
    let base = folded(base);
    dir.len() >= base.len() && dir[..base.len()] == base[..]
}

pub fn has_parent_component(path: &Path) -> bool {
    path.components().any(|c| c == Component::ParentDir)
}

/// Takes the environment as a map and the build kind, and returns the targets or the
/// refusal. Pure: it reads nothing but its arguments.
pub fn resolve(env: &HashMap<OsString, OsString>, kind: BuildKind) -> Result<Targets, Refusal> {
    let pasteboard = env.get(OsStr::new(PASTEBOARD_VAR));
    let qipi_home = env.get(OsStr::new(HOME_VAR));
    let home = env.get(OsStr::new("HOME")).map(OsString::as_os_str);

    match kind {
        BuildKind::Release => {
            // Set means present, even empty.
            for (var, value) in [(PASTEBOARD_VAR, pasteboard), (HOME_VAR, qipi_home)] {
                if value.is_some() {
                    return Err(refuse(format!(
                        "{var} is set, and an installed qipi refuses it: it is for tests only"
                    )));
                }
            }
            Ok(Targets {
                pasteboard: PasteboardTarget::General,
                records_dir: default_dir(home)?.join("records"),
            })
        }
        BuildKind::Debug => {
            let name = match pasteboard {
                None => {
                    return Err(refuse(format!(
                        "{PASTEBOARD_VAR} must be set in a debug build"
                    )));
                }
                Some(v) if v.is_empty() => {
                    return Err(refuse(format!("{PASTEBOARD_VAR} is empty")));
                }
                Some(v) => v,
            };
            let name = name
                .to_str()
                .ok_or_else(|| refuse(format!("{PASTEBOARD_VAR} is not valid UTF-8")))?;
            if !name.starts_with(TEST_PREFIX) {
                return Err(refuse(format!(
                    "{PASTEBOARD_VAR} must begin with {TEST_PREFIX}"
                )));
            }

            let dir = match qipi_home {
                None => return Err(refuse(format!("{HOME_VAR} must be set in a debug build"))),
                Some(v) if v.is_empty() => return Err(refuse(format!("{HOME_VAR} is empty"))),
                Some(v) => Path::new(v),
            };
            if !dir.is_absolute() {
                return Err(refuse(format!("{HOME_VAR} is not an absolute path")));
            }
            if has_parent_component(dir) {
                return Err(refuse(format!("{HOME_VAR} has a .. component")));
            }
            let default = default_dir(home)?;
            if is_or_under(dir, &default) {
                return Err(refuse(format!(
                    "{HOME_VAR} is, or lies under, the default records directory"
                )));
            }
            Ok(Targets {
                pasteboard: PasteboardTarget::Named(name.to_owned()),
                records_dir: dir.join("records"),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/someone";
    const PB: &str = "qipi-test-a6";
    const QH: &str = "/private/var/folders/xy/qipi-a6";

    fn env(pairs: &[(&str, &str)]) -> HashMap<OsString, OsString> {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    /// The refusal's message, or "ok".
    fn outcome(pairs: &[(&str, &str)], kind: BuildKind) -> String {
        match resolve(&env(pairs), kind) {
            Ok(_) => "ok".to_owned(),
            Err(Refusal(m)) => m,
        }
    }

    #[test]
    fn a6_debug_kind_table() {
        use BuildKind::Debug;
        let cases: &[(&[(&str, &str)], &str)] = &[
            // Valid.
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB), (HOME_VAR, QH)],
                "ok",
            ),
            // QIPI_PASTEBOARD unset, empty, without the prefix.
            (
                &[("HOME", HOME), (HOME_VAR, QH)],
                "QIPI_PASTEBOARD must be set",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, ""), (HOME_VAR, QH)],
                "QIPI_PASTEBOARD is empty",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, "scratch"), (HOME_VAR, QH)],
                "must begin with",
            ),
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, "Apple CFPasteboard general"),
                    (HOME_VAR, QH),
                ],
                "must begin with",
            ),
            // QIPI_HOME unset, empty, relative, with `..`.
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB)],
                "QIPI_HOME must be set",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB), (HOME_VAR, "")],
                "QIPI_HOME is empty",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB), (HOME_VAR, "tmp/qipi")],
                "not an absolute path",
            ),
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (HOME_VAR, "/tmp/x/../qipi"),
                ],
                ".. component",
            ),
            // Equal to, or under, the default directory, in any case.
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (HOME_VAR, "/Users/someone/Library/Application Support/qipi"),
                ],
                "default records directory",
            ),
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (HOME_VAR, "/Users/someone/Library/Application Support/qipi/"),
                ],
                "default records directory",
            ),
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (
                        HOME_VAR,
                        "/Users/someone/Library/Application Support/qipi/records",
                    ),
                ],
                "default records directory",
            ),
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (
                        HOME_VAR,
                        "/users/SOMEONE/library/application support/QIPI/x",
                    ),
                ],
                "default records directory",
            ),
            // Beside the default directory is fine.
            (
                &[
                    ("HOME", HOME),
                    (PASTEBOARD_VAR, PB),
                    (
                        HOME_VAR,
                        "/Users/someone/Library/Application Support/qipi-other",
                    ),
                ],
                "ok",
            ),
            // HOME unset, empty, relative: needed for the comparison.
            (&[(PASTEBOARD_VAR, PB), (HOME_VAR, QH)], "HOME is not set"),
            (
                &[("HOME", ""), (PASTEBOARD_VAR, PB), (HOME_VAR, QH)],
                "HOME is empty",
            ),
            (
                &[("HOME", "someone"), (PASTEBOARD_VAR, PB), (HOME_VAR, QH)],
                "HOME is not an absolute path",
            ),
        ];
        for (pairs, expected) in cases {
            let got = outcome(pairs, Debug);
            assert!(
                got.contains(expected),
                "{pairs:?}: expected {expected:?}, got {got:?}"
            );
        }
    }

    #[test]
    fn a6_debug_kind_targets() {
        let t = resolve(
            &env(&[("HOME", HOME), (PASTEBOARD_VAR, PB), (HOME_VAR, QH)]),
            BuildKind::Debug,
        )
        .unwrap();
        assert_eq!(t.pasteboard, PasteboardTarget::Named(PB.to_owned()));
        assert_eq!(t.records_dir, Path::new(QH).join("records"));
    }

    #[test]
    fn a6_release_kind_table() {
        use BuildKind::Release;
        let cases: &[(&[(&str, &str)], &str)] = &[
            (&[("HOME", HOME)], "ok"),
            // Either variable set, even empty, even valid, is a refusal.
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB)],
                "QIPI_PASTEBOARD is set",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, "")],
                "QIPI_PASTEBOARD is set",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, "scratch")],
                "QIPI_PASTEBOARD is set",
            ),
            (&[("HOME", HOME), (HOME_VAR, QH)], "QIPI_HOME is set"),
            (&[("HOME", HOME), (HOME_VAR, "")], "QIPI_HOME is set"),
            (
                &[("HOME", HOME), (HOME_VAR, "tmp/qipi")],
                "QIPI_HOME is set",
            ),
            (
                &[("HOME", HOME), (HOME_VAR, "/tmp/x/../qipi")],
                "QIPI_HOME is set",
            ),
            (
                &[
                    ("HOME", HOME),
                    (HOME_VAR, "/Users/someone/Library/Application Support/qipi"),
                ],
                "QIPI_HOME is set",
            ),
            (
                &[("HOME", HOME), (PASTEBOARD_VAR, PB), (HOME_VAR, QH)],
                "is set",
            ),
            // HOME unset, empty, relative.
            (&[], "HOME is not set"),
            (&[("HOME", "")], "HOME is empty"),
            (&[("HOME", "someone")], "HOME is not an absolute path"),
        ];
        for (pairs, expected) in cases {
            let got = outcome(pairs, Release);
            assert!(
                got.contains(expected),
                "{pairs:?}: expected {expected:?}, got {got:?}"
            );
        }
    }

    #[test]
    fn a6_release_kind_targets() {
        let t = resolve(&env(&[("HOME", HOME)]), BuildKind::Release).unwrap();
        assert_eq!(t.pasteboard, PasteboardTarget::General);
        assert_eq!(
            t.records_dir,
            Path::new("/Users/someone/Library/Application Support/qipi/records")
        );
    }

    #[test]
    fn test_code_is_debug_kind() {
        assert_eq!(BuildKind::current(), BuildKind::Debug);
    }
}
