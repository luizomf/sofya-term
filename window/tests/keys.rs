//! `sofya list-keys` of the app, which is the one that knows its keys: what is typed after the command reaches the list.

use std::{
    fs,
    os::unix::fs::DirBuilderExt as _,
    path::PathBuf,
    process::{self, Command, Stdio},
};

#[test]
fn the_app_prints_the_keys_that_answer_to_the_word_typed_after_the_command() {
    let home = PathBuf::from("/tmp").join(format!("sofya-keys-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let say = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya"));
        command.args(arguments).env("SOFYA_STATE_DIR", &home).env("HOME", &home).env_remove("SSH_CONNECTION");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = sofya_kernel::output(&mut command).unwrap();
        let [out, error] = [output.stdout, output.stderr].map(|said| String::from_utf8(said).unwrap());
        (output.status.code(), out, error)
    };
    let (all, split, none, wrong) =
        (say(&["list-keys"]), say(&["lsk", "split"]), say(&["list-keys", "xyzzy"]), say(&["list-keys", "-x"]));
    let second = say(&["list-keys", "split", "xyzzy"]);
    fs::remove_dir_all(&home).unwrap();
    let (code, said, error) = all;
    assert!(code == Some(0) && error.is_empty(), "{error}");
    assert!(
        said.starts_with("Tabs\n") && said.contains("\nSplits\n") && said.contains("\nSearch and copy\n"),
        "{said}"
    );
    let (code, said, error) = split;
    assert!(code == Some(0) && error.is_empty(), "{error}");
    assert!(said.contains("\nSplits\n") && !said.contains("a new tab") && said.lines().count() > 8, "{said}");
    let (code, said, error) = none;
    assert_eq!((code, &*said), (Some(1), ""), "{error}");
    assert!(error.starts_with("sofya: no key answers to xyzzy. The groups: Tabs, "), "{error}");
    assert_eq!(wrong.0, Some(2), "{}", wrong.2);
    assert_eq!((second.0, &*second.1), (Some(1), ""), "every word that was typed gets there: {}", second.2);
}
