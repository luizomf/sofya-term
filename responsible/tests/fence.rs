//! Tests can't reach the files of whoever runs them, nor make macOS ask for them: see tools/fence.sh.

use std::{
    env,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Command,
};

#[test]
fn a_test_has_a_home_of_its_own_and_fails_when_it_leaves_something_there() {
    let home = env::var("HOME").unwrap();
    assert!(home.starts_with("/tmp/sofya-home-"), "cargo runs the tests by tools/fence.sh, and {home} is somebody's");
    // This stands for a test program, which the fence knows by its path. On a Mac there's no sandbox here, since one
    // can't start in another.
    let folder = PathBuf::from("/tmp").join(format!("sofya-written-{}", std::process::id()));
    let deps = folder.join("target/debug/deps");
    let bin = folder.join("bin");
    fs::create_dir_all(&deps).unwrap();
    fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink("/bin/sh", deps.join("sh")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", bin.join("uname")).unwrap();
    let path = format!("{}:{}", bin.display(), env::var("PATH").unwrap());
    let run = |script: &str| {
        let fence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/fence.sh");
        let mut fence = Command::new(fence);
        let said = fence.arg(deps.join("sh")).args(["-c", script]).env("PATH", &path).output().unwrap();
        (said.status.code(), String::from_utf8(said.stderr).unwrap())
    };
    let quiet = run("mkdir -p ~/.cache; echo faster > ~/.cache/fonts; exit 3");
    let (code, said) = run("echo ls >> ~/.sh_history");
    // Only that home is deleted at the end: not what a link in it leads to, nor what a failed `mktemp` prints.
    let kept = folder.join("kept");
    fs::write(&kept, "").unwrap();
    let linked = run(&format!("ln -s '{0}' ~/link; cd /; rm -r ~; ln -s '{0}' ~", folder.display()));
    let mktemp = bin.join("mktemp");
    fs::write(&mktemp, format!("#!/bin/sh\necho '{}'\n", folder.display())).unwrap();
    fs::set_permissions(&mktemp, Permissions::from_mode(0o755)).unwrap();
    let (misled, _) = run("exit 0");
    assert!(kept.exists(), "it deleted what isn't its own");
    fs::remove_dir_all(folder).unwrap();
    assert_eq!((linked.0, misled), (Some(0), Some(1)), "{}", linked.1);
    assert_eq!(quiet, (Some(3), String::new()), "its own code, and what a library keeps is nobody's");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.ends_with(":\n.sh_history\nls\n"), "which file and what's in it: {said}");
}

#[cfg(target_os = "macos")]
#[test]
fn what_a_test_starts_dies_where_macos_would_ask() {
    use std::os::unix::process::ExitStatusExt as _;

    // It stands for the Desktop. Without a fence, macOS would ask nobody about it.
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
