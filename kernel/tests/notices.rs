//! Messages of the system, with a name of our own.
#![cfg(target_os = "macos")]

use std::{ffi::CString, process::Command};

use sofya_kernel::Notices;

#[test]
fn whoever_waits_for_a_notice_hears_of_it() {
    let name = format!("sofya.test.{}", std::process::id());
    let mut notices = Notices::of(&CString::new(name.clone()).expect("no zero in it")).expect("there's room");
    for _ in 0..2 {
        assert!(Command::new("notifyutil").args(["-p", &name]).status().expect("it's of macOS").success());
        notices.wait().expect("one more");
    }
}
