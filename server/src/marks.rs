//! Has the user's shell mark its commands. zsh and bash read a file of ours before the user's own. fish does it by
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

pub fn runs(shell: &OsStr) -> Runs {
    match Path::new(shell).file_name().and_then(OsStr::to_str) {
        Some("zsh") => Runs::MarkedShell,
        Some("bash") if can_mark(shell) => Runs::MarkedBash,
        _ => Runs::Shell,
    }
}

/// The user's shell, as a login shell.
pub fn start(shell: &OsStr, list: &List) -> Command {
    let command = Command::new(shell);
    let marked = match runs(shell) {
        Runs::MarkedShell => put_file(&list.state().join("zsh"), ".zshenv", ZSHENV).map(|file| (true, file)),
        Runs::MarkedBash => put_file(&list.state().join("bash"), "env", BASHENV).map(|file| (false, file)),
        Runs::Shell | Runs::Command => return command.arg("-l"),
    };
    // If the file can't be written, the shell just has no marks.
    match marked {
        Ok((true, file)) => instead(command, "ZDOTDIR", "SOFYA_ZDOTDIR", file.parent().unwrap_or(&file)).arg("-l"),
        // bash expands the value of `ENV`. With one of these characters it would find no file, and then not read the
        // user's either.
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

/// Sets this variable for the shell, and keeps the user's own value under another name, from which our file restores
/// it.
fn instead(shell: Command, name: &str, kept: &str, value: &Path) -> Command {
    let shell = match env::var_os(name) {
        Some(own) => shell.env(kept, own),
        None => shell.env_remove(kept),
    };
    shell.env(name, value)
}

/// Whether this bash can be told to mark without changing what its user has.
fn can_mark(bash: &OsStr) -> bool {
    static IS_NEW: OnceLock<bool> = OnceLock::new();
    // Our file ends the POSIX mode, but with these variables the user asked for it, or for an option that our file also
    // resets.
    let is_posix = ["POSIXLY_CORRECT", "SHELLOPTS", "BASHOPTS"].iter().any(|name| env::var_os(name).is_some());
    // In that mode bash refuses functions with special characters in their names, such as `BASH_FUNC_my-tool%%`.
    let is_odd = |name: &[u8]| {
        let function = name.strip_prefix(b"BASH_FUNC_").and_then(|name| name.strip_suffix(b"%%"));
        function.is_some_and(|name| !name.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_'))
    };
    !is_posix
        && !env::vars_os().any(|(name, _)| is_odd(name.as_encoded_bytes()))
        && *IS_NEW.get_or_init(|| version(bash).is_some_and(|version| version >= [5, 1]))
}

/// The version that it prints. Its path isn't enough: the bash of macOS is from 2007 and wouldn't read our file, and
/// another shell may be called `bash`. This reads none of the user's files.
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
    // Many windows may wake at once, and none may read a file that another has only half written.
    let draft = folder.join(process::id().to_string());
    fs::write(&draft, text)?;
    fs::rename(&draft, &file)?;
    Ok(file)
}
