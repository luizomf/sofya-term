//! Opens an address that a program printed. It may be hostile, so nothing here can run a file.

use std::thread;

use crate::system;

pub fn open(address: &str) {
    if has_a_program(address) {
        let address = address.to_owned();
        // Somebody has to wait for its end.
        thread::spawn(move || system::open(&address));
    }
}

/// Whether it's a site or an email address, which the system opens with the program for it. A file isn't opened by the
/// system, which may run it: see `cli/src/look.rs`.
fn has_a_program(address: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| address.starts_with(scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sites_and_email_reach_the_system() {
        for address in ["https://a.b/c", "http://a.b", "mailto:me@a.b"] {
            assert!(has_a_program(address), "{address:?}");
        }
        for address in [
            "file://mac/Applications/A.app",
            "ssh://a.b",
            "tel:1",
            "javascript:alert(1)",
            "HTTPS://a.b",
            " https://a.b",
            "file:-a",
            "-a",
            "",
        ] {
            assert!(!has_a_program(address), "{address:?}");
        }
    }
}
