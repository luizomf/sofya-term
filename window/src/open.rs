//! Opens an address that a program showed. It may be hostile, so nothing here can run a file.

use std::{ffi::OsString, os::unix::ffi::OsStringExt, thread};

use crate::system;

/// What an address leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A site or an email address, for the program that the system has for it.
    Address(String),
    /// Only to be shown in its folder: opening one may run it.
    File(OsString),
}

pub fn open(address: &str) {
    let Some(target) = target(address) else { return };
    // Somebody has to wait for it to end.
    thread::spawn(move || system::open(target));
}

/// None for any kind but a site, an email address and a file.
fn target(address: &str) -> Option<Target> {
    let has_a_program = ["https://", "http://", "mailto:"].iter().any(|scheme| address.starts_with(scheme));
    let shown = file(address).map(Target::File);
    shown.or_else(|| has_a_program.then(|| Target::Address(address.into())))
}

/// The path in `file://HOST/PATH`, where %41 stands for an A.
pub fn file(address: &str) -> Option<OsString> {
    let address = address.strip_prefix("file://")?;
    let mut rest = &address.as_bytes()[address.find('/')?..];
    let mut path = vec![];
    while let [first, after @ ..] = rest {
        let digits = after.get(..2).filter(|_| *first == b'%').and_then(|digits| str::from_utf8(digits).ok());
        if let Some(byte) = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            path.push(byte);
            rest = &after[2..];
        } else {
            path.push(*first);
            rest = after;
        }
    }
    Some(OsString::from_vec(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_path() {
        assert_eq!(file("file://my-mac/a%20b/%C3%A1.txt"), Some("/a b/á.txt".into()));
        assert_eq!(file("file:///100%/x%zz"), Some("/100%/x%zz".into()), "not everything after a % is a number");
        assert_eq!(file("file://nothing"), None);
        assert_eq!(file("https://a.b/c"), None);
    }

    #[test]
    fn only_sites_email_and_files_reach_open_and_never_as_an_option() {
        for address in ["https://a.b/c", "http://a.b", "mailto:me@a.b"] {
            assert_eq!(target(address), Some(Target::Address(address.into())));
        }
        for (address, file) in [("file://mac/Applications/A.app", "/Applications/A.app"), ("file:///-a/x", "/-a/x")] {
            assert_eq!(target(address), Some(Target::File(file.into())), "shown, not opened");
        }
        for address in ["ssh://a.b", "tel:1", "javascript:alert(1)", "HTTPS://a.b", " https://a.b", "file:-a", "-a", ""]
        {
            assert_eq!(target(address), None, "{address:?}");
        }
    }
}
