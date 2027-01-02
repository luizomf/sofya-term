//! `sofya look`, in a window as a click opens it: what it shows, what it gives to the editor, and what takes its place.

use std::{
    io::{BufRead as _, BufReader},
    os::unix::fs::PermissionsExt as _,
    process::{ChildStdin, ChildStdout, Stdio},
};

use image::{DynamicImage, ImageFormat, Rgb as Color, RgbImage};
use sofya_cli::{Look, News, Order, Ordered, hear};
use sofya_panes::Windows;

use super::*;

/// Not the one that `look` takes where a terminal doesn't say.
const CELL: [u16; 2] = [10, 20];
const SOFYA: &str = env!("CARGO_BIN_EXE_sofya-cli");

impl Home {
    /// The editor of its user says what it was given, and stays as an editor does.
    fn with_editor(name: &str) -> Self {
        let home = Self::new(name);
        let editor = home.folder.join("my editor");
        let script =
            "#!/bin/sh\nfor word do printf '%s\\0' \"$word\"; done >> \"$HOME/edited\"\necho edits\nexec cat\n";
        fs::write(&editor, script).unwrap();
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        // Only the files of the shell say which one it is, as for an app that was opened from the Dock.
        fs::write(home.folder.join(".profile"), "export EDITOR=\"'$HOME/my editor' --wait\"\n").unwrap();
        home
    }

    fn edited(&self) -> Vec<String> {
        let edited = fs::read_to_string(self.folder.join("edited")).unwrap_or_default();
        edited.split_terminator('\0').map(ToOwned::to_owned).collect()
    }

    fn until_frame(&self, pane: u32, what: &str, done: impl Fn(&Frame) -> bool) -> Frame {
        self.until_frame_of(pane, [8, 16], what, done)
    }

    fn until_frame_of(&self, pane: u32, cell: [u16; 2], what: &str, done: impl Fn(&Frame) -> bool) -> Frame {
        let end = Instant::now() + PATIENCE;
        loop {
            let frame = self.frame_of(pane, SIZE, cell);
            if done(&frame) {
                return frame;
            }
            assert!(Instant::now() < end, "it never came to {what}:\n{}", frame.text());
            thread::sleep(MOMENT);
        }
    }

    fn look(&self, path: &Path) -> u32 {
        self.open("looks", &[SOFYA, "look", "--", path.to_str().unwrap()])
    }

    fn press(&self, pane: u32, key: &str) {
        let mut command = std::process::Command::new(SOFYA);
        command.args(["send-keys", "-t", &format!("%{pane}"), key]).env("SOFYA_STATE_DIR", &self.folder);
        let pressed = sofya_kernel::output(command.env_remove("SOFYA_LIST").env_remove("SOFYA_PANE")).unwrap();
        assert!(pressed.status.success(), "{pressed:?}");
    }

    /// Wakes the pane, as the tab that shows it does.
    fn wake(&self, pane: u32) {
        let panes = self.list.read().unwrap();
        let pane = panes.iter().find(|one| one.number == pane).unwrap();
        let command: Vec<_> = pane.runs().iter().map(|word| word.to_str().unwrap()).collect();
        self.start(&server(), pane, &command);
    }

    /// The panes of its window, from left to right.
    fn beside(&self, pane: u32) -> Vec<u32> {
        let (panes, splits) = self.list.read_windows().unwrap();
        Windows::of(&panes, &splits).of_pane(pane).unwrap().panes().map(|pane| pane.number).collect()
    }

    fn until_gone(&self, pane: u32) {
        self.wait_until("its end", || self.list.read().unwrap().iter().all(|one| one.number != pane));
    }
}

/// Opens files as the app does in a tab of another machine.
struct Relay(Child, ChildStdin, BufReader<ChildStdout>);

impl Relay {
    fn new(home: &Home) -> Self {
        let mut relay = std::process::Command::new(SOFYA);
        relay.args(["relay", "--orders"]).env("SOFYA_STATE_DIR", &home.folder).env("HOME", &home.folder);
        relay.env("SHELL", "/bin/sh").env_remove("SOFYA_LIST").env_remove("SOFYA_PANE");
        let mut relay = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (to, from) = (relay.stdin.take().unwrap(), BufReader::new(relay.stdout.take().unwrap()));
        Self(relay, to, from)
    }

    fn look(&mut self, beside: u32, path: &Path, has_room: bool) -> Result<u32, String> {
        let order = Order::Look(Look { beside, has_room, path: Some(path.into()), line: Some(12) });
        writeln!(self.1, "{}", serde_json::to_string(&Ordered { id: 1, order }).unwrap()).unwrap();
        loop {
            if let Some(answer) = hear::<News>(&mut self.2).unwrap().answers.into_iter().next() {
                return answer.wrong.map_or_else(|| Ok(answer.pane.unwrap()), Err);
            }
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = self.2.read_line(&mut String::new());
    }
}

#[test]
fn a_picture_of_each_format_is_drawn_to_fit_and_a_key_closes_it() {
    let home = Home::new("look-picture");
    // 80 columns of 10 pixels and 22 rows of 20 are 800 by 440.
    let picture = DynamicImage::from(RgbImage::from_pixel(1280, 64, Color([200, 30, 40])));
    for (format, key) in
        [(ImageFormat::Png, "q"), (ImageFormat::Jpeg, "Enter"), (ImageFormat::Gif, "Escape"), (ImageFormat::WebP, "q")]
    {
        let path = home.folder.join("plot"); // the name says nothing
        picture.save_with_format(&path, format).unwrap();
        let pane = home.look(&path);
        // It may be drawn once before this window says how large a cell is, and then again.
        let is_drawn = |frame: &Frame| frame.pictures.values().map(|picture| picture.size).eq([[800, 40]]);
        let frame = home.until_frame_of(pane, CELL, "a picture that fits", is_drawn);
        let drawn = frame.pictures.values().next().unwrap();
        let pixel = &drawn.pixels[..4];
        let near = pixel.iter().zip([200, 30, 40, 255]).all(|(one, other)| one.abs_diff(other) < 12);
        assert!(near, "{format:?}: {pixel:?}");
        assert!(frame.text().contains("plot  1280 × 64  q closes it"), "{}", frame.text());
        let is_narrow = |frame: &Frame| frame.pictures.values().map(|picture| picture.size).eq([[400, 20]]);
        let end = Instant::now() + PATIENCE;
        while !is_narrow(&home.frame_of(pane, [40, 24], CELL)) {
            assert!(Instant::now() < end, "it stayed as wide as before");
            thread::sleep(MOMENT);
        }
        home.press(pane, key);
        home.until_gone(pane);
    }
}

#[test]
fn what_cannot_be_shown_says_so_with_its_folder_and_runs_nothing() {
    let home = Home::with_editor("look-words");
    let folder = home.folder.join("odd");
    fs::create_dir_all(folder.join("A.app")).unwrap();
    fs::create_dir(folder.join("`touch ran`")).unwrap();
    for (name, holds) in [("a.pdf", &b"%PDF-1.7 a"[..]), ("run", b"\xcf\xfa\0\0"), ("`touch ran`/a.rs", b"text")] {
        fs::write(folder.join(name), holds).unwrap();
        fs::set_permissions(folder.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(folder.join("\x1b]2;owned\x07.txt"), "text").unwrap();
    // A header alone, of 30,000 by 30,000 pixels: nobody should make room for those.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x75\x30\0\0\x75\x30\x08\x06\0\0\0".to_vec();
    png.extend(crc(&png[12..]).to_be_bytes());
    png.extend(b"\0\0\0\0IDAT\x35\xaf\x06\x1e");
    fs::write(folder.join("huge.png"), png).unwrap();
    fs::write(folder.join("cut.png"), b"\x89PNG\r\n\x1a\nno more").unwrap();
    for (name, why) in [
        ("A.app", "A.app is a folder."),
        ("a.pdf", "a.pdf is neither a picture that Sofya knows nor a text."),
        ("run", "run is neither a picture that Sofya knows nor a text."),
        ("gone.rs", "gone.rs isn't on this machine."),
        ("`touch ran`/a.rs", "a.rs has a character in its path"),
        ("\x1b]2;owned\x07.txt", "?]2;owned?.txt has a character in its path"),
        ("huge.png", "huge.png is too large to show: 30000 × 30000 pixels."),
        ("cut.png", "cut.png can't be shown: "),
    ] {
        let pane = home.look(&folder.join(name));
        let text = home.until_frame(pane, why, |frame| frame.text().contains("q closes it")).text();
        assert!(text.contains(why) && text.contains("It's in /"), "{name}: {text}");
        home.press(pane, "q");
        home.until_gone(pane);
    }
    assert_eq!(home.edited(), [""; 0]);
    assert!(!home.folder.join("ran").exists() && !folder.join("ran").exists());
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 })
    })
}

#[test]
fn a_text_reaches_the_editor_as_one_argument_whatever_its_name() {
    let home = Home::with_editor("look-text");
    for name in ["-c quit", "+!touch ran", "$(touch ran)", "a;touch ran", "a' \"b", "%2e%2e", "à long name #1"] {
        let _ = fs::remove_file(home.folder.join("edited"));
        let path = home.folder.join(name);
        fs::write(&path, "text").unwrap();
        let pane = home.look(&path);
        home.until_frame(pane, "the editor", |frame| frame.text().contains("edits"));
        assert_eq!(home.edited(), ["--wait", path.to_str().unwrap()]);
        home.press(pane, "C-d");
        home.until_gone(pane);
    }
    assert!(!home.folder.join("ran").exists());
}

#[test]
fn a_text_opens_in_less_if_nobody_chose_an_editor_and_says_so_if_the_editor_is_not_there() {
    let home = Home::new("look-less");
    let path = home.folder.join("a.txt");
    let lines: Vec<_> = (1..100).map(|line| format!("line {line}")).collect();
    fs::write(&path, lines.join("\n")).unwrap();
    let pane = home.open("looks", &[SOFYA, "look", "-l", "42", "--", path.to_str().unwrap()]);
    home.until_frame(pane, "its line", |frame| frame.text().starts_with("line 42"));
    // With `+42g` the `less` of a Mac would lose the first key after a new size.
    home.until_frame_of(pane, CELL, "its line again", |frame| frame.text().starts_with("line 42"));
    thread::sleep(Duration::from_millis(200));
    // It runs no command and opens no editor.
    for key in ["!", "v"] {
        home.press(pane, key);
        home.until_frame_of(pane, CELL, "a refusal", |frame| frame.text().contains("not available"));
        home.press(pane, "Enter");
        home.until_frame_of(pane, CELL, "its text", |frame| !frame.text().contains("not available"));
    }
    home.press(pane, "q");
    home.until_gone(pane);
    fs::write(home.folder.join(".profile"), "export VISUAL=/nowhere/editor\n").unwrap();
    let pane = home.look(&path);
    home.until_frame(pane, "why not", |frame| frame.text().contains("a.txt can't be opened: the editor in VISUAL"));
    home.press(pane, "q");
    home.until_gone(pane);
}

/// Both read a line of a text as options of theirs, if their user has that on. It has run commands.
#[test]
fn vim_goes_to_the_line_and_takes_no_option_from_the_text() {
    let home = Home::new("look-vim");
    let path = home.folder.join("a.txt");
    fs::write(&path, "one\ntwo\nthree\n# vim: set ts=3:\n").unwrap();
    let saw = home.folder.join("saw");
    let its_file = "autocmd!\nset nocompatible modeline modelines=5\n\
                    autocmd VimEnter * call writefile([&ts . ' ' . line('.')], $HOME . '/saw') | quit\n";
    fs::create_dir_all(home.folder.join(".config/nvim")).unwrap();
    fs::write(home.folder.join(".vimrc"), its_file).unwrap();
    fs::write(home.folder.join(".config/nvim/init.vim"), its_file).unwrap();
    let path_of_programs = env::var_os("PATH").unwrap();
    for editor in ["vim", "nvim"] {
        // Not every machine has both. Neovim writes a log in the home of its user, even to say its version.
        let mut folders = env::split_paths(&path_of_programs);
        if !folders.any(|folder| folder.join(editor).is_file()) {
            continue;
        }
        let folders = "export XDG_CONFIG_HOME=$HOME/.config XDG_DATA_HOME=$HOME XDG_STATE_HOME=$HOME; unset VIMINIT";
        fs::write(home.folder.join(".profile"), format!("{folders}\nexport EDITOR={editor}\n")).unwrap();
        let pane = home.open("looks", &[SOFYA, "look", "-l", "2", "--", path.to_str().unwrap()]);
        home.until_gone(pane);
        assert_eq!(fs::read_to_string(&saw).unwrap(), "8 2\n", "{editor}");
        fs::remove_file(&saw).unwrap();
    }
}

#[test]
fn the_next_file_takes_the_place_of_a_picture_and_never_that_of_an_editor() {
    let home = Home::with_editor("look-place");
    let picture = home.folder.join("plot.png");
    RgbImage::from_pixel(8, 8, Color([1, 2, 3])).save(&picture).unwrap();
    let text = home.folder.join("notes");
    fs::write(&text, "text").unwrap();
    let shell = home.open("looks", &[]);
    let mut relay = Relay::new(&home);
    let why = relay.look(shell, &picture, false).unwrap_err();
    assert!(why.contains("no room"), "{why}");

    let first = relay.look(shell, &picture, true).unwrap();
    assert_eq!(home.beside(shell), [shell, first]);
    home.wake(first);
    home.until_frame(first, "a picture", |frame| !frame.pictures.is_empty());
    // It needs no room of its own.
    let second = relay.look(shell, &picture, false).unwrap();
    home.until_gone(first);
    assert_eq!(home.beside(shell), [shell, second]);
    home.wake(second);
    home.until_frame(second, "a picture", |frame| !frame.pictures.is_empty());
    let editor = relay.look(shell, &text, false).unwrap();
    home.until_gone(second);
    home.wake(editor);
    home.until_frame(editor, "the editor", |frame| frame.text().contains("edits"));

    assert!(relay.look(shell, &picture, false).is_err(), "an editor makes no room");
    let third = relay.look(shell, &picture, true).unwrap();
    home.wake(third);
    home.until_frame(third, "a picture", |frame| !frame.pictures.is_empty());
    let fourth = relay.look(shell, &picture, false).unwrap();
    home.until_gone(third);
    assert_eq!(home.beside(shell), [shell, fourth, editor]);
    assert!(home.list.is_awake(editor));
}
