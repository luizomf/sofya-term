//! How the user's shell is told to mark its commands: zsh reads a file of ours before the user's own. fish does it by
//! itself, and any other shell is left as it is.

use std::{env, ffi::OsStr, fs, io, path::Path, process};

use pty_process::blocking::Command;
use sofya_panes::{List, make_private};

const ZSHENV: &str = include_str!("zshenv");

pub fn can_mark(shell: &OsStr) -> bool {
    Path::new(shell).file_name().is_some_and(|name| name == "zsh")
}

/// Has a zsh that is about to start read our file. If it can't be written, the shell is only silent.
pub fn ask_for_marks(shell: Command, list: &List) -> Command {
    let folder = list.state().join("zsh");
    if let Err(error) = put_file(&folder) {
        eprintln!("the shell won't tell when a command ends: {error}");
        return shell;
    }
    let shell = match env::var_os("ZDOTDIR") {
        Some(own) => shell.env("SOFYA_ZDOTDIR", own),
        None => shell.env_remove("SOFYA_ZDOTDIR"),
    };
    shell.env("ZDOTDIR", folder)
}

fn put_file(folder: &Path) -> io::Result<()> {
    let file = folder.join(".zshenv");
    if fs::read(&file).is_ok_and(|there| there == ZSHENV.as_bytes()) {
        return Ok(());
    }
    make_private(folder)?;
    // Many windows may wake at once, and none may read half of what another writes.
    let draft = folder.join(process::id().to_string());
    fs::write(&draft, ZSHENV)?;
    fs::rename(&draft, &file)
}
