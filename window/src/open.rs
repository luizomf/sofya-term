//! Opens an address that a program showed. It may be hostile, so nothing here can run a file.

use std::{ffi::OsString, os::unix::ffi::OsStringExt, process::Command, thread};

/// With the program the Mac has for it. A file is only shown in its folder: opening one may run it.
pub fn open(address: &str) {
    let mut command = Command::new("/usr/bin/open");
    if let Some(file) = file(address) {
        command.arg("-R").arg(file);
    } else if ["https://", "http://", "mailto:"].iter().any(|scheme| address.starts_with(scheme)) {
        command.arg(address);
    } else {
        return;
    }
    // Somebody has to wait for it to end.
    thread::spawn(move || command.status());
}

/// The path in `file://HOST/PATH`, where %41 stands for an A.
fn file(address: &str) -> Option<OsString> {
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
}
