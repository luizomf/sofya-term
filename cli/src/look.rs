//! `sofya look FILE`: shows a file in the terminal where it runs. The app opens it beside a shell when its user clicks
//! on a path.
//!
//! A program printed that path, so it may be hostile, and so may the file. Nothing here runs a file, and no line for a
//! shell is ever made of its name: it goes from one program to the next as one argument or variable.

mod picture;
mod screen;

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{File, Metadata},
    io::{self, IsTerminal as _, Read as _, Seek as _},
    os::unix::{ffi::OsStrExt as _, process::CommandExt as _},
    path::{self, Path, PathBuf},
    process::Command,
    thread,
};

use image::ImageFormat;
use rustix::fs::{Mode, OFlags, open};
use sofya_panes::{
    FOR_A_LINE, List, Pane, Side, Spot, Window as Tiles, Windows, own_program, readable, shell, text::quote,
};

use crate::{Done, Failure, orders::Look, parse_with};

const NAME: &str = "look";
/// An option for the same program inside of the user's shell, whose files say which editor they have and where it is.
/// It has the line to go to, or 0. The path is in `PATH_THERE`.
const INSIDE: &str = "inside=";
/// An option for after an editor that couldn't be run.
const UNEDITED: &str = "unedited";
const PATH_THERE: &str = "SOFYA_LOOK";
/// A file with a zero in its beginning is no text. Git looks at as much.
const BEGINNING: u64 = 8000;
/// These go to a line with `+12` before the file. Any other editor only gets the file.
const TAKE_A_LINE: [&str; 12] =
    ["less", "vi", "vim", "nvim", "view", "nano", "micro", "emacs", "emacsclient", "hx", "helix", "kak"];

const NO_MODELINE: [&str; 3] = ["augroup sofya_look", "autocmd BufReadPre * setlocal nomodeline", "augroup END"];

/// What is there, as far as this can show it.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Picture(ImageFormat),
    Text,
    /// Why it can't be shown, as it goes on after the name.
    Other(String),
}

pub fn look(_: &List, arguments: &[OsString]) -> Done {
    let given = parse_with(NAME, arguments, "", "l", &[INSIDE, UNEDITED])?;
    let line = given.text('l').map_err(Failure::Usage)?.map(str::parse::<u32>).transpose();
    let line = line.map_err(|_| Failure::Usage("-l takes the number of a line".into()))?;
    if let Some(line) = given.word("inside").map_err(Failure::Usage)? {
        // With a `/` at its beginning no editor takes it for an option.
        let path = env::var_os(PATH_THERE).map(PathBuf::from).filter(|path| path.is_absolute());
        let path = path.ok_or_else(|| Failure::Usage("there's no file to look at".into()))?;
        return Err(edit(&path, line.parse().ok().filter(|line| *line > 0)).into());
    }
    let [file] = given.rest.as_slice() else { return Err(Failure::Usage("look takes one file".into())) };
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err(Failure::Other("look shows a file in a terminal, and this is none".into()));
    }
    let path = path::absolute(file)?;
    let why = if given.has_word(UNEDITED) {
        "can't be opened: the editor in VISUAL or EDITOR, or less without one, didn't run".into()
    } else {
        match kind(&path) {
            Ok((Some(mut file), Kind::Picture(format))) => match picture::read(&mut file, format) {
                Ok(picture) => return Ok(screen::show(&path, &screen::Shown::Picture(picture)).map(|()| None)?),
                Err(why) => why,
            },
            Ok((_, Kind::Text)) => match path.canonicalize() {
                Ok(real) if is_safe_to_edit(&real) => return Err(ask_shell(&real, line)?.into()),
                Ok(_) => "has a character in its path that an editor may take for a command, so it isn't opened".into(),
                Err(error) => format!("can't be read: {error}"),
            },
            Ok((_, Kind::Other(why))) => why,
            Ok((None, Kind::Picture(_))) => "can't be read".into(), // only what was opened is a picture
            Err(error) if error.kind() == io::ErrorKind::NotFound => "isn't on this machine".into(),
            Err(error) => format!("can't be read: {error}"),
        }
    };
    Ok(screen::show(&path, &screen::Shown::Words(why)).map(|()| None)?)
}

/// By what is in it, since a name says nothing.
fn kind(path: &Path) -> io::Result<(Option<File>, Kind)> {
    let other = |about: &Metadata| {
        let what = if about.is_dir() { "is a folder" } else { "isn't a file that can be read" };
        (!about.is_file()).then(|| Kind::Other(what.into()))
    };
    // Before it's opened, since that alone makes some devices do something.
    if let Some(other) = other(&path.metadata()?) {
        return Ok((None, other));
    }
    // It may be another one by now, and opening a pipe would wait for somebody to write to it.
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let mut file = File::from(open(path, flags, Mode::empty())?);
    if let Some(other) = other(&file.metadata()?) {
        return Ok((None, other));
    }
    let mut beginning = vec![];
    (&file).take(BEGINNING).read_to_end(&mut beginning)?;
    file.rewind()?;
    Ok((Some(file), kind_of(&beginning)))
}

fn kind_of(beginning: &[u8]) -> Kind {
    match image::guess_format(beginning) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)) => {
            Kind::Picture(format)
        }
        _ if beginning.contains(&0) || beginning.starts_with(b"%PDF-") => {
            Kind::Other("is neither a picture that Sofya knows nor a text".into())
        }
        _ => Kind::Text,
    }
}

/// Vim and Neovim have each run a command that was between two backticks in the name of a folder.
fn is_safe_to_edit(path: &Path) -> bool {
    let name = path.as_os_str();
    !name.as_bytes().contains(&b'`') && !name.to_string_lossy().contains(char::is_control)
}

/// Becomes the user's shell, which reads its files and becomes this program again. Returns only if that fails.
fn ask_shell(path: &Path, line: Option<u32>) -> io::Result<io::Error> {
    let mut again = OsString::from("exec ");
    again.push(quote(own_program()?.as_os_str()));
    again.push(format!(" {NAME} --{INSIDE}{}", line.unwrap_or_default()));
    Ok(Command::new(shell()).args([OsStr::new(FOR_A_LINE), &again]).env(PATH_THERE, path).exec())
}

/// Becomes the editor. Returns only if that fails.
fn edit(path: &Path, line: Option<u32>) -> io::Error {
    let own = match own_program() {
        Ok(own) => own,
        Err(error) => return error,
    };
    let chosen = ["VISUAL", "EDITOR"].iter().find_map(|name| env::var(name).ok().filter(|one| !one.trim().is_empty()));
    let mut command = Command::new("/bin/sh");
    if chosen.is_none() {
        // So that it runs nothing, whatever the user set for their own use of it.
        command.env("LESSSECURE", "1");
        for name in ["LESS", "LESSOPEN", "LESSCLOSE"] {
            command.env_remove(name);
        }
    }
    let editor = chosen.as_deref().unwrap_or("less");
    command.arg("-c").arg(script(editor)).arg(own).args(options(editor, line)).arg(path);
    command.env_remove(PATH_THERE).exec()
}

/// Runs the editor as Git does: what its user set is a piece of a shell's line, which may have options and quotes. The
/// file isn't in it, and comes as the last argument. `$0` is this program.
fn script(editor: &str) -> String {
    // The shell becomes an editor that is surely there, so that the tab has its name.
    let exec = if found(first_word(editor)).is_some() { "exec " } else { "" };
    format!(
        "{exec}{editor} \"$@\"\ncase $? in 126 | 127) for last do :; done; exec \"$0\" {NAME} --{UNEDITED} -- \"$last\";; esac"
    )
}

fn first_word(editor: &str) -> &str {
    editor.split_whitespace().next().unwrap_or_default()
}

/// What goes between the editor and the file, which is never an option itself, since it begins with a `/`.
fn options(editor: &str, line: Option<u32>) -> Vec<String> {
    let program = first_word(editor);
    let named = |path: &Path| path.file_name().map_or_default(|name| name.to_string_lossy().into_owned());
    let name = named(Path::new(program));
    // On most systems `vi` is a link to some Vim.
    let real =
        found(program).and_then(|path| path.canonicalize().ok()).map_or_else(|| name.clone(), |path| named(&path));
    // Systems have a `vim.basic` or a `vimx` too.
    let is_vim = real.starts_with("vim") || ["nvim", "gvim", "mvim"].contains(&real.as_str());
    let mut options = vec![];
    if is_vim {
        // A text can set options in a line of its own, and that has run commands. Their vimrc comes after this and may
        // turn it on, as `set nocompatible` does, or clear the commands that are in no group.
        for command in NO_MODELINE {
            options.extend(["--cmd".into(), command.into()]);
        }
    }
    if let Some(line) = line {
        // Not `+12g` for less, which loses the next key after each new size with that.
        if is_vim || TAKE_A_LINE.contains(&name.as_str()) {
            options.push(format!("+{line}"));
        }
    }
    options
}

fn found(program: &str) -> Option<PathBuf> {
    let folders =
        if program.contains('/') { vec![PathBuf::new()] } else { env::split_paths(&env::var_os("PATH")?).collect() };
    folders.into_iter().map(|folder| folder.join(program)).find(|path| path.is_file())
}

/// Opens a file at the right of a shell, asleep until somebody shows it.
///
/// What was opened so before in that window, and only shows something, makes room for it. An editor never does: it may
/// have what nobody saved.
///
/// # Errors
/// When the list can't be read or changed, or there's no room.
pub fn open_beside(list: &List, Look { beside, has_room, path, line }: Look) -> io::Result<u32> {
    let path = path.ok_or_else(|| io::Error::other("there's no file to look at"))?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let like = windows.pane(beside).ok_or_else(|| io::Error::other(format!("%{beside} has just ended")))?;
    let mut shown = windows.of_pane(beside).into_iter().flat_map(Tiles::panes);
    let viewer = shown.find(|pane| pane.number != beside && is_viewer(list, pane)).map(|pane| pane.number);
    if viewer.is_none() && !has_room {
        return Err(io::Error::other(NO_ROOM));
    }
    let mut command = vec![own_program()?.into_os_string(), NAME.into()];
    command.extend(line.map(|line| format!("-l{line}").into()));
    command.extend(["--".into(), path.into_os_string()]);
    // Not the folder of the file, which may have settings for an editor that came with it.
    let folder = list.folder_of(like).filter(|folder| folder.is_dir()).or_else(env::home_dir);
    list.set_splits_aside()?; // only a person asks for this, in an app
    let spot = Spot { of: viewer.unwrap_or(beside), whole: false, with: None, side: Side::Right, share: 0.5 };
    let new = list.split(spot, |_| Pane { folder, command, rerun: true, ..Pane::default() })?;
    let new = new.map_err(io::Error::other)?.number;
    if let Some(viewer) = viewer {
        let list = list.clone();
        // Its end may take a moment, and the new one has all of its room after that.
        thread::Builder::new().name("viewer".into()).spawn(move || {
            if is_viewer_still(&list, viewer)
                && let Err(error) = list.kill(viewer)
            {
                eprintln!("%{viewer} stays: {error}");
            }
        })?;
    }
    Ok(new)
}

pub const NO_ROOM: &str = "there's no room here for another shell";

/// Whether it was opened by a click and still is this program. Once it has become a shell or an editor it's that.
fn is_viewer(list: &List, pane: &Pane) -> bool {
    let is_look = pane.runs().get(1).is_some_and(|word| word == NAME);
    is_look && is_viewer_still(list, pane.number)
}

fn is_viewer_still(list: &List, number: u32) -> bool {
    let runs = list.shell(number).ok().flatten().and_then(sofya_kernel::program);
    let own = own_program().ok();
    runs.zip(own).is_some_and(|(runs, own)| runs.file_name() == own.file_name())
}

/// The name for a line on the screen, and the folder that it's in.
fn names(path: &Path) -> [String; 2] {
    let [name, folder] = [path.file_name(), path.parent().map(Path::as_os_str)];
    [name.unwrap_or(path.as_os_str()), folder.unwrap_or(path.as_os_str())].map(|part| readable(&part.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_a_file_says_what_it_is() {
        assert_eq!(kind_of(b"\x89PNG\r\n\x1a\n"), Kind::Picture(ImageFormat::Png));
        assert_eq!(kind_of(b"BM is how a bitmap begins"), Kind::Text);
        assert_eq!(kind_of(b"<html>"), Kind::Text);
        assert_eq!(kind_of(b""), Kind::Text);
        for other in [&b"%PDF-1.7"[..], b"II*\0", b"\x7fELF\0"] {
            assert!(matches!(kind_of(other), Kind::Other(_)), "{other:?}");
        }
    }

    #[test]
    fn no_part_of_a_path_that_an_editor_may_run_goes_to_it() {
        for safe in ["/a b/c'd.rs", "/$(x)/a;b", "/-a/+b"] {
            assert!(is_safe_to_edit(Path::new(safe)), "{safe}");
        }
        for hostile in ["/`x`/a.rs", "/a/`", "/a\n/b", "/a/\x1b[2J"] {
            assert!(!is_safe_to_edit(Path::new(hostile)), "{hostile:?}");
        }
        // No text, as Linux allows.
        for hostile in [&b"/a\xff\n/b"[..], b"/a\xff\x1b[2J", b"/\xe9 \x07"] {
            assert!(!is_safe_to_edit(Path::new(OsStr::from_bytes(hostile))), "{hostile:?}");
        }
        assert!(is_safe_to_edit(Path::new(OsStr::from_bytes(b"/\xe9.rs"))));
    }

    #[test]
    fn only_an_editor_that_takes_a_line_gets_it() {
        let quiet: Vec<_> = NO_MODELINE.iter().flat_map(|command| ["--cmd", command]).collect();
        assert_eq!(options("/nowhere/nvim -p", Some(7)), [&quiet[..], &["+7"]].concat());
        for vim in ["/nowhere/nvim", "/nowhere/vim.basic", "/nowhere/vimx", "/nowhere/mvim", "gvim -f"] {
            assert_eq!(options(vim, None), quiet, "{vim}");
        }
        assert_eq!(options("/nowhere/nano -l", Some(7)), ["+7"]);
        assert_eq!(options("less", Some(7)), ["+7"]);
        assert_eq!(options("'/nowhere/my editor' --wait", Some(7)), [""; 0]);
    }

    #[test]
    fn the_shell_becomes_an_editor_that_is_there() {
        assert!(script("/bin/cat -u").starts_with("exec /bin/cat -u \"$@\"\n"));
        for other in ["/nowhere/vim", "A=1 /bin/cat", "'/bin/cat'"] {
            assert!(script(other).starts_with(other), "{other}");
        }
    }
}
