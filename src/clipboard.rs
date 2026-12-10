//! The clipboard, read and written as bytes (qp-001 §2.2).
//!
//! qipi calls `NSPasteboard` itself and runs no external tool, so the locale is not an
//! input. It uses the data calls, never the string calls, with type
//! `public.utf8-plain-text`.

use std::cell::OnceCell;

use objc2::rc::{Retained, autoreleasepool};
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
    /// A number the clipboard raises each time any program replaces its contents
    /// (qp-001 §2.11). Reading it reads no content.
    fn change_count(&self) -> isize;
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

/// Every call into the pasteboard, the lazy open included, runs inside its own autorelease
/// pool. `dataForType:` hands back an object that is released only when a pool drains, and
/// a command-line process has none unless it makes one, so without this a list or a
/// stream would keep every text it read until it quits (qp-001 §2.11). The bytes are
/// copied out before the pool drains.
impl Clipboard for MacPasteboard {
    fn write(&self, bytes: &[u8]) -> bool {
        autoreleasepool(|_| {
            let pasteboard = self.pasteboard();
            pasteboard.clearContents();
            let data = NSData::with_bytes(bytes);
            pasteboard.setData_forType(Some(&data), unsafe { NSPasteboardTypeString })
        })
    }

    fn read(&self) -> Option<Vec<u8>> {
        autoreleasepool(|_| {
            self.pasteboard()
                .dataForType(unsafe { NSPasteboardTypeString })
                .map(|data| data.to_vec())
        })
    }

    fn change_count(&self) -> isize {
        autoreleasepool(|_| self.pasteboard().changeCount())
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
    use std::cell::{Cell, RefCell};

    use super::Clipboard;

    /// An in-memory clipboard for unit tests. It can be told to fail its write, or to read
    /// back other bytes than were written. Like a pasteboard, it raises its change count on
    /// each write and each clear; it can be given bytes as another program's copy would
    /// give them, or cleared without data as a copy is between its two calls. It counts its
    /// data reads and its change-count reads.
    #[derive(Default)]
    pub struct MemClipboard {
        content: RefCell<Option<Vec<u8>>>,
        fail_write: bool,
        read_other: Option<Vec<u8>>,
        count: Cell<isize>,
        data_reads: Cell<usize>,
        count_reads: Cell<usize>,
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

        /// Another program's copy: the count rises and the bytes are there.
        pub fn copied_by_other(&self, bytes: &[u8]) {
            self.clear();
            self.set_without_raise(bytes);
        }

        /// The first half of a copy: the contents cleared, the count raised, no data yet.
        pub fn clear(&self) {
            self.count.set(self.count.get() + 1);
            *self.content.borrow_mut() = None;
        }

        /// The second half of a copy: the data set, the count left where it is.
        pub fn set_without_raise(&self, bytes: &[u8]) {
            *self.content.borrow_mut() = Some(bytes.to_vec());
        }

        /// How many times `read` was called.
        pub fn data_reads(&self) -> usize {
            self.data_reads.get()
        }

        /// How many times `change_count` was called.
        pub fn count_reads(&self) -> usize {
            self.count_reads.get()
        }
    }

    impl Clipboard for MemClipboard {
        fn write(&self, bytes: &[u8]) -> bool {
            self.count.set(self.count.get() + 1);
            if self.fail_write {
                *self.content.borrow_mut() = None;
                return false;
            }
            *self.content.borrow_mut() = Some(bytes.to_vec());
            true
        }

        fn read(&self) -> Option<Vec<u8>> {
            self.data_reads.set(self.data_reads.get() + 1);
            self.read_other
                .clone()
                .or_else(|| self.content.borrow().clone())
        }

        fn change_count(&self) -> isize {
            self.count_reads.set(self.count_reads.get() + 1);
            self.count.get()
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
