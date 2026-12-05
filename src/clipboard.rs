//! The clipboard, read and written as bytes (qp-001 §2.2).
//!
//! qipi calls `NSPasteboard` itself and runs no external tool, so the locale is not an
//! input. It uses the data calls, never the string calls, with type
//! `public.utf8-plain-text`.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardNameGeneral, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};

use crate::targets::PasteboardTarget;

/// What the copy flow and the list need from a clipboard. They take it as a parameter, so
/// unit tests can pass one that lives in memory.
pub trait Clipboard {
    /// Clear the clipboard, then set `bytes` as its plain-text data. False when the set
    /// failed.
    fn write(&self, bytes: &[u8]) -> bool;
    /// The clipboard's plain-text data, if it has any.
    fn read(&self) -> Option<Vec<u8>>;
}

/// An `NSPasteboard`: the general one, or one opened by name for tests. It is opened on
/// first use, so that refusing a file never touches it.
pub struct MacPasteboard {
    target: PasteboardTarget,
    pasteboard: OnceCell<Retained<NSPasteboard>>,
}

impl MacPasteboard {
    /// Refuses the general pasteboard's name in every build, before anything is opened.
    pub fn new(target: &PasteboardTarget) -> Result<Self, String> {
        if let PasteboardTarget::Named(name) = target
            && *name == general_name()
        {
            return Err("refusing to open the general pasteboard by name".to_owned());
        }
        Ok(MacPasteboard {
            target: target.clone(),
            pasteboard: OnceCell::new(),
        })
    }

    fn pasteboard(&self) -> &NSPasteboard {
        self.pasteboard.get_or_init(|| match &self.target {
            PasteboardTarget::General => general(),
            PasteboardTarget::Named(name) => named(name),
        })
    }
}

impl Clipboard for MacPasteboard {
    fn write(&self, bytes: &[u8]) -> bool {
        let pasteboard = self.pasteboard();
        pasteboard.clearContents();
        let data = NSData::with_bytes(bytes);
        pasteboard.setData_forType(Some(&data), unsafe { NSPasteboardTypeString })
    }

    fn read(&self) -> Option<Vec<u8>> {
        self.pasteboard()
            .dataForType(unsafe { NSPasteboardTypeString })
            .map(|data| data.to_vec())
    }
}

fn general_name() -> String {
    unsafe { NSPasteboardNameGeneral }.to_string()
}

/// The one function that reaches the user's clipboard. A debug-kind build, test code
/// included, never gets past its first line.
fn general() -> Retained<NSPasteboard> {
    if cfg!(any(test, debug_assertions)) {
        panic!("qipi: a debug-kind build never opens the user's clipboard");
    }
    NSPasteboard::generalPasteboard()
}

fn named(name: &str) -> Retained<NSPasteboard> {
    // `new` refused this already; checked again where the pasteboard is opened.
    assert_ne!(
        name,
        general_name(),
        "refusing the general pasteboard by name"
    );
    let pasteboard = NSPasteboard::pasteboardWithName(&NSString::from_str(name));
    let opened = pasteboard.name().to_string();
    assert_eq!(
        opened, name,
        "a named pasteboard came back under another name"
    );
    pasteboard
}

#[cfg(test)]
pub mod memory {
    use std::cell::RefCell;

    use super::Clipboard;

    /// An in-memory clipboard for unit tests. It can be told to fail its write, or to read
    /// back other bytes than were written.
    #[derive(Default)]
    pub struct MemClipboard {
        content: RefCell<Option<Vec<u8>>>,
        fail_write: bool,
        read_other: Option<Vec<u8>>,
    }

    impl MemClipboard {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn holding(bytes: &[u8]) -> Self {
            let clipboard = Self::default();
            *clipboard.content.borrow_mut() = Some(bytes.to_vec());
            clipboard
        }

        pub fn failing_write() -> Self {
            MemClipboard {
                fail_write: true,
                ..Self::default()
            }
        }

        pub fn reading_back(other: &[u8]) -> Self {
            MemClipboard {
                read_other: Some(other.to_vec()),
                ..Self::default()
            }
        }
    }

    impl Clipboard for MemClipboard {
        fn write(&self, bytes: &[u8]) -> bool {
            if self.fail_write {
                *self.content.borrow_mut() = None;
                return false;
            }
            *self.content.borrow_mut() = Some(bytes.to_vec());
            true
        }

        fn read(&self) -> Option<Vec<u8>> {
            self.read_other
                .clone()
                .or_else(|| self.content.borrow().clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_general_name_is_refused_by_name() {
        let target = PasteboardTarget::Named(general_name());
        assert!(MacPasteboard::new(&target).is_err());
    }

    #[test]
    #[should_panic(expected = "never opens the user's clipboard")]
    fn the_general_pasteboard_panics_in_test_code() {
        // Calls the opener alone: even with a broken guard, nothing is read or written.
        general();
    }
}
