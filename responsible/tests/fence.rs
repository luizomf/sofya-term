//! No test gets to the files of whoever runs it, nor makes macOS ask for them: see tools/fence.sh.
#![cfg(target_os = "macos")]

use std::{env, fs, os::unix::process::ExitStatusExt as _, path::Path, process::Command};

#[test]
fn a_test_has_an_empty_home_and_what_it_starts_dies_where_macos_would_ask() {
    assert_eq!(env::var("HOME").unwrap(), "/var/empty", "cargo runs the tests by tools/fence.sh");
    // It stands for the Desktop. With no fence, nobody is asked about it.
    let folder = Path::new("/tmp").join(format!("sofya-fenced-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let file = folder.join("file");
    fs::write(&file, "").unwrap();
    let read = Command::new("/bin/sh").args(["-lc", "cat \"$0\"; exit $?"]).arg(&file).status().unwrap();
    let listed = Command::new("/bin/ls").arg(&folder).status().unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(folder).unwrap();
    assert_eq!((read.code(), listed.signal()), (Some(128 + 9), Some(9)));
}
