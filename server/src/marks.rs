//! How the user's shell is told to mark its commands: zsh and bash read a file of ours before the user's own. fish does it by
//! itself, and any other shell is left as it is.

use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::OnceLock,
};

use pty_process::blocking::Command;
use sofya_panes::{List, make_private};

use crate::turn::Runs;

const ZSHENV: &str = include_str!("zshenv");
const BASHENV: &str = include_str!("bashenv");

/// What runs in a window of this shell: one that is told to mark its commands, or any other.
pub fn runs(shell: &OsStr) -> Runs {
    match Path::new(shell).file_name().and_then(OsStr::to_str) {
        Some("zsh") => Runs::MarkedShell,
        Some("bash") if can_mark(shell) => Runs::MarkedBash,
        _ => Runs::Shell,
    }
}

/// The user's shell, which begins as one that they log in to.
pub fn start(shell: &OsStr, list: &List) -> Command {
    let command = Command::new(shell);
    let marked = match runs(shell) {
        Runs::MarkedShell => put_file(&list.state().join("zsh"), ".zshenv", ZSHENV).map(|file| (true, file)),
        Runs::MarkedBash => put_file(&list.state().join("bash"), "env", BASHENV).map(|file| (false, file)),
        Runs::Shell | Runs::Command => return command.arg("-l"),
    };
    // If it can't be written, the shell is only silent.
    match marked {
        Ok((true, file)) => instead(command, "ZDOTDIR", "SOFYA_ZDOTDIR", file.parent().unwrap_or(&file)).arg("-l"),
        // bash looks for something to expand in that name, and with no file there it would read none of the user's.
        Ok((false, file)) if !file.as_os_str().as_encoded_bytes().iter().any(|byte| b"$`\\".contains(byte)) => {
            instead(command, "ENV", "SOFYA_ENV", &file).args(["--posix", "-l"])
        }
        Ok(_) => command.arg("-l"),
        Err(error) => {
            eprintln!("the shell won't tell when a command ends: {error}");
            command.arg("-l")
        }
    }
}

/// Gives the shell this value, and what the user has there by another name, for our file to put back.
fn instead(shell: Command, name: &str, kept: &str, value: &Path) -> Command {
    let shell = match env::var_os(name) {
        Some(own) => shell.env(kept, own),
        None => shell.env_remove(kept),
    };
    shell.env(name, value)
}

/// Whether this bash can be told without changing what its user has.
fn can_mark(bash: &OsStr) -> bool {
    static IS_NEW: OnceLock<bool> = OnceLock::new();
    // Our file has it leave POSIX mode, where these say that it stays. And it takes back an option that came with the mode,
    // which the last one may have asked for.
    let is_posix = ["POSIXLY_CORRECT", "SHELLOPTS", "BASHOPTS"].iter().any(|name| env::var_os(name).is_some());
    // In that mode it takes no function whose name isn't a plain one, as `BASH_FUNC_my-tool%%`.
    let is_odd = |name: &[u8]| {
        let function = name.strip_prefix(b"BASH_FUNC_").and_then(|name| name.strip_suffix(b"%%"));
        function.is_some_and(|name| !name.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_'))
    };
    !is_posix
        && !env::vars_os().any(|(name, _)| is_odd(name.as_encoded_bytes()))
        && *IS_NEW.get_or_init(|| version(bash).is_some_and(|version| version >= [5, 1]))
}

/// By what it says, and not by where it is: the bash that comes with macOS is of 2007 and reads no such file, and
/// what has that name may be another shell. This reads no file of the user's.
fn version(bash: &OsStr) -> Option<[u32; 2]> {
    let mut asked = process::Command::new(bash);
    asked.arg("--version").env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null());
    let said = String::from_utf8(asked.output().ok()?.stdout).ok()?;
    let mut numbers = said.strip_prefix("GNU bash, version ")?.split('.').map(str::parse);
    Some([numbers.next()?.ok()?, numbers.next()?.ok()?])
}

fn put_file(folder: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    let file = folder.join(name);
    if fs::read(&file).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(file);
    }
    make_private(folder)?;
    // Many windows may wake at once, and none may read half of what another writes.
    let draft = folder.join(process::id().to_string());
    fs::write(&draft, text)?;
    fs::rename(&draft, &file)?;
    Ok(file)
}
