//! Reads the address of a file, as programs write them in a terminal and as lists of files have them.

use std::{ffi::OsString, os::unix::ffi::OsStringExt as _, path::PathBuf};

/// The file of an address, and the line in it, as in `file:///a.rs#12`.
#[must_use]
pub fn place(address: &str) -> Option<(PathBuf, Option<u32>)> {
    let (path, line) = address.rsplit_once('#').map_or((address, None), |(path, line)| {
        line.parse().map_or((address, None), |line| (path, Some(line).filter(|line| *line > 0)))
    });
    Some((file(path)?.into(), line))
}

/// The path in `file://HOST/PATH`, where %41 stands for an A.
#[must_use]
pub fn file(address: &str) -> Option<OsString> {
    let address = address.strip_prefix("file://")?;
    Some(OsString::from_vec(decoded(address.get(address.find('/')?..)?)))
}

/// With the byte that each `%41` stands for.
#[must_use]
pub fn decoded(text: &str) -> Vec<u8> {
    let mut rest = text.as_bytes();
    let mut bytes = vec![];
    while let [first, after @ ..] = rest {
        let digits = after.get(..2).filter(|_| *first == b'%').and_then(|digits| str::from_utf8(digits).ok());
        if let Some(byte) = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            bytes.push(byte);
            rest = after.get(2..).unwrap_or_default();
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
        assert_eq!(place("file:///a%23b.rs#12"), Some(("/a#b.rs".into(), Some(12))));
        assert_eq!(place("file:///a.rs"), Some(("/a.rs".into(), None)));
        assert_eq!(place("file:///a.rs#0"), Some(("/a.rs".into(), None)));
        assert_eq!(place("file:///issue #x"), Some(("/issue #x".into(), None)));
        assert_eq!(place("https://a.b/c#12"), None);
    }
}
