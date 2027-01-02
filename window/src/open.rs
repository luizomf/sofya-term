//! Opens an address that a program printed. It may be hostile, so nothing here can run a file.

use std::{ffi::OsString, os::unix::ffi::OsStringExt, thread};

use crate::system;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A site or an email address, which the system opens with the program for it.
    Address(String),
    /// A file, which is only shown in its folder, since opening it may run it.
    File(OsString),
}

pub fn open(address: &str) {
    let Some(target) = target(address) else { return };
    // Somebody has to wait for its end.
    thread::spawn(move || system::open(target));
}

/// None for anything else than a site, an email address or a file.
fn target(address: &str) -> Option<Target> {
    let has_a_program = ["https://", "http://", "mailto:"].iter().any(|scheme| address.starts_with(scheme));
    let shown = place(address).map(Target::File);
    shown.or_else(|| has_a_program.then(|| Target::Address(address.into())))
}

/// The path in `file://HOST/PATH`, where %41 stands for an A.
pub fn file(address: &str) -> Option<OsString> {
    let address = address.strip_prefix("file://")?;
    Some(OsString::from_vec(decoded(&address[address.find('/')?..])))
}

/// The same without the number of a line, as in `file:///a.rs#12`.
pub fn place(address: &str) -> Option<OsString> {
    let is_line = |line: &str| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit());
    file(address.rsplit_once('#').filter(|(_, line)| is_line(line)).map_or(address, |(path, _)| path))
}

pub fn decoded(text: &str) -> Vec<u8> {
    let mut rest = text.as_bytes();
    let mut bytes = vec![];
    while let [first, after @ ..] = rest {
        let digits = after.get(..2).filter(|_| *first == b'%').and_then(|digits| str::from_utf8(digits).ok());
        if let Some(byte) = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            bytes.push(byte);
            rest = &after[2..];
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    bytes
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
    fn the_number_after_a_file_is_a_line_and_other_words_are_its_name() {
        assert_eq!(place("file:///a%23b.rs#12"), Some("/a#b.rs".into()));
        assert_eq!(place("file:///a.rs"), Some("/a.rs".into()));
        assert_eq!(place("file:///issue #x"), Some("/issue #x".into()));
        assert_eq!(place("https://a.b/c#12"), None);
    }

    #[test]
    fn only_sites_email_and_files_reach_open_and_never_as_an_option() {
        for address in ["https://a.b/c", "http://a.b", "mailto:me@a.b"] {
            assert_eq!(target(address), Some(Target::Address(address.into())));
        }
        for (address, file) in [("file://mac/Applications/A.app", "/Applications/A.app"), ("file:///-a/x#12", "/-a/x")]
        {
            assert_eq!(target(address), Some(Target::File(file.into())), "shown, not opened");
        }
        for address in ["ssh://a.b", "tel:1", "javascript:alert(1)", "HTTPS://a.b", " https://a.b", "file:-a", "-a", ""]
        {
            assert_eq!(target(address), None, "{address:?}");
        }
    }
}
