//! What's pasted or dropped into a tab of another machine: a file or a picture goes there, and its path there is typed.

use super::{
    far::{Machine, until},
    *,
};

/// Has a terminal as Claude Code has, and writes down all that is typed.
const PROGRAM: &str = r#"
#include <fcntl.h>
#include <termios.h>
#include <unistd.h>
int main(int count, char **words) {
    struct termios raw;
    tcgetattr(0, &raw);
    cfmakeraw(&raw);
    tcsetattr(0, TCSANOW, &raw);
    int to = open(words[count - 1], O_CREAT | O_TRUNC | O_WRONLY, 0600);
    write(1, "\x1b[?2004h", 8);
    char bytes[4096];
    for (ssize_t size; (size = read(0, bytes, sizeof bytes)) > 0;) write(to, bytes, size);
}
"#;
/// What stands for a picture: nobody here looks at it.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n and more \x00\x03\x1a\x1b[201~";

struct Typed {
    file: PathBuf,
}

impl Typed {
    /// Runs a program with this name in the tab that shows.
    fn in_front(app: &mut App, name: &str) -> Self {
        let (source, program) = (app.folder.join("program.c"), app.folder.join(name));
        fs::write(&source, PROGRAM).unwrap();
        assert!(Command::new("clang").arg("-o").arg(&program).arg(source).status().unwrap().success());
        let file = app.folder.join(format!("typed-{name}"));
        let _ = fs::remove_file(&file);
        app.say(&format!("text {} {}", program.display(), file.display()));
        until("the program runs", || file.exists(), String::new);
        let typed = Self { file };
        // It has its terminal, and the app has heard what runs there.
        until(
            "it's known",
            || {
                app.say("keys d");
                thread::sleep(Duration::from_millis(150));
                typed.now().ends_with("ddd")
            },
            || typed.now(),
        );
        typed
    }

    fn now(&self) -> String {
        String::from_utf8(fs::read(&self.file).unwrap()).unwrap()
    }

    /// What's typed from now on, once it ends so.
    fn after(&self, act: impl FnOnce(), ending: &str) -> String {
        let before = self.now().len();
        act();
        let new = || self.now()[before..].to_owned();
        until(&format!("{ending:?}"), || new().ends_with(ending), || format!("{:?}", new()));
        new()
    }
}

/// The path of a paste, as a shell reads it.
fn pasted(typed: &str) -> PathBuf {
    let path = typed.strip_prefix("\x1b[200~").and_then(|path| path.strip_suffix("\x1b[201~"));
    assert!(path.is_some(), "{typed:?}");
    let path = path.unwrap();
    assert!(!path.replace("\\ ", "").contains(' '), "one path: {path}");
    path.replace('\\', "").into()
}

/// With a tab of `box` in front.
fn open(name: &str) -> (App, Machine, PathBuf) {
    let (mut app, mut machines) = App::with_machines(name, &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    let there = machines.remove(0);
    assert_eq!(app.place(), there.home());
    let picture = app.folder.join("it's a (1).png");
    fs::write(&picture, PICTURE).unwrap();
    (app, there, picture)
}

const END: &str = "\x1b[201~";

#[test]
fn a_picture_pasted_or_dropped_goes_to_the_machine_of_the_tab() {
    let (mut app, there, picture) = open("send");
    let program = Typed::in_front(&mut app, "claude");
    let whole = |typed: &str, name: &str| {
        let path = pasted(typed);
        assert_eq!(fs::read(&path).unwrap(), PICTURE);
        assert!(path.ends_with(name) && there.files().contains(&path), "{path:?} of {:?}", there.files());
        path
    };
    let mut paths = vec![];
    for (copies, key, held, name) in [
        ("copy-picture", "9 v", "control", "picture.png"),
        ("copy-picture", "9 v", "command", "picture.png"),
        ("copy-file", "9 v", "control", "it's a (1).png"),
        ("copy-file", "9 v", "command", "it's a (1).png"),
    ] {
        app.say(&format!("{copies} {}", picture.display()));
        paths.push(whole(&program.after(|| app.press(key, held), END), name));
    }
    paths.push(whole(&program.after(|| app.say(&format!("drop {}", picture.display())), END), "it's a (1).png"));
    assert_eq!(there.files().len(), paths.len(), "none in the place of another");

    // What it's no use to send is as in any tab.
    app.say("copy word");
    assert_eq!(program.after(|| app.press("9 v", "command"), END), "\x1b[200~word\x1b[201~");
    assert_eq!(program.after(|| app.press("9 v", "control"), "\x16"), "\x16");
    app.say(&format!("drop {}", app.folder.display()));
    assert_eq!(program.after(|| app.say("keys s"), "s"), "s", "a folder stays here");
    assert_eq!(there.files().len(), paths.len());
}

#[test]
fn control_v_is_of_a_program_that_wants_no_picture_and_here_nothing_changes() {
    let (mut app, there, picture) = open("keep");
    let editor = Typed::in_front(&mut app, "editor");
    app.say(&format!("copy-picture {}", picture.display()));
    assert_eq!(editor.after(|| app.press("9 v", "control"), "\x16"), "\x16");
    let path = pasted(&editor.after(|| app.press("9 v", "command"), END));
    assert_eq!(fs::read(path).unwrap(), PICTURE, "nothing else would come of this one");

    app.press("18 1", "command");
    app.until_the_shell_answers();
    let program = Typed::in_front(&mut app, "claude");
    app.press("9 v", "command");
    assert_eq!(program.after(|| app.press("9 v", "control"), "\x16"), "\x16", "it finds the picture by itself");
    app.say(&format!("copy-file {}", picture.display()));
    assert_eq!(pasted(&program.after(|| app.press("9 v", "command"), END)), picture);
    assert_eq!(pasted(&program.after(|| app.say(&format!("drop {}", picture.display())), END)), picture);
    assert_eq!(there.files().len(), 1);
}

#[test]
fn what_is_typed_waits_for_the_picture_and_whoever_gives_up_leaves_nothing_there() {
    let (mut app, there, picture) = open("wait");
    let program = Typed::in_front(&mut app, "claude");
    let large = app.folder.join("large.bin");
    fs::write(&large, vec![7; 30_000_000]).unwrap();
    app.say(&format!("copy-picture {}", picture.display()));

    there.be_slow(true);
    let before = program.now();
    app.press("9 v", "control");
    app.say("text look");
    app.press("9 v", "control");
    app.say("text and here");
    thread::sleep(Duration::from_millis(700));
    assert_eq!(program.now(), before, "a line would go without its picture");
    let typed = program.after(|| there.be_slow(false), "and here\r");
    let parts: Vec<_> = typed.split_inclusive(END).collect();
    assert_eq!(parts.len(), 3, "{typed:?}");
    let [first, second, rest] = [parts[0], parts[1], parts[2]];
    let second = second.strip_prefix("look\r").unwrap();
    assert!(pasted(first) != pasted(second) && rest == "and here\r", "{typed:?}");

    for gives_up in [true, false] {
        there.be_slow(true);
        let before = there.files().len();
        app.say(&format!("drop {}", large.display()));
        app.say("text look");
        until("it's on its way", || there.files().len() > before, || format!("{:?}", there.files()));
        thread::sleep(Duration::from_millis(500));
        let gone = || there.files().len() == before;
        if gives_up {
            assert_eq!(program.after(|| app.press("53 \u{1b}", ""), "look"), "look", "and no Enter");
            until("nothing is left of it", gone, || format!("{:?}", there.files()));
            there.be_slow(false);
        } else {
            there.cut();
            until("nor when there's no way any more", gone, || format!("{:?}", there.files()));
            there.be_slow(false);
            there.mend();
        }
    }
    let end = Instant::now() + PATIENCE;
    let before = program.now().len();
    while !program.now()[before..].contains(END) {
        assert!(Instant::now() < end, "it never came back: {:?}", program.now());
        app.press("9 v", "control");
        thread::sleep(Duration::from_millis(300));
    }
    assert!(!program.now()[before..].contains("look"), "what was typed without a way is lost, as ever");
}
