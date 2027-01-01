//! A file or a picture that is pasted or dropped into a tab of another machine goes there, and its path there is typed.

use super::{
    far::{Machine, far, until},
    *,
};

/// Sets up its terminal as Claude Code does, and writes down everything that is typed. After a `!` its editor has the
/// keyboard, a program of the same group, until a `.`.
const PROGRAM: &str = r#"
#include <fcntl.h>
#include <string.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>
int main(int count, char **words) {
    struct termios raw;
    tcgetattr(0, &raw);
    cfmakeraw(&raw);
    tcsetattr(0, TCSANOW, &raw);
    int is_editor = strstr(words[0], "editor") != NULL;
    int to = open(words[count - 1], O_CREAT | O_APPEND | O_WRONLY | (is_editor ? 0 : O_TRUNC), 0600);
    write(1, "\x1b[?2004h", 8);
    char bytes[4096];
    for (ssize_t size; (size = read(0, bytes, sizeof bytes)) > 0;) {
        write(to, bytes, size);
        if (is_editor && bytes[size - 1] == '.') return 0;
        if (!is_editor && bytes[size - 1] == '!') {
            char editor[4096];
            strcpy(editor, words[0]);
            strcpy(strrchr(editor, '/') + 1, "editor");
            if (!fork()) execl(editor, editor, words[count - 1], NULL);
            wait(NULL);
        }
    }
}
"#;
/// In place of a picture, since nothing here decodes it.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n and more \x00\x03\x1a\x1b[201~";

struct Typed {
    file: PathBuf,
}

impl Typed {
    /// Runs a program with this name in the tab in front.
    fn in_front(app: &mut App, name: &str) -> Self {
        let source = app.folder.join("program.c");
        fs::write(&source, PROGRAM).unwrap();
        for name in [name, "editor"] {
            let clang = sofya_kernel::output(Command::new("clang").arg("-o").arg(app.folder.join(name)).arg(&source));
            assert!(clang.unwrap().status.success());
        }
        let file = app.folder.join(format!("typed-{name}"));
        let _ = fs::remove_file(&file);
        app.say(&format!("text {} {}", app.folder.join(name).display(), file.display()));
        until("the program runs", || file.exists(), String::new);
        let typed = Self { file };
        typed.until_known(app);
        typed
    }

    /// Waits until it has set up its terminal, and the app knows that it runs.
    fn until_known(&self, app: &mut App) {
        let before = self.now().len();
        until(
            "it's known",
            || {
                app.say("keys d");
                thread::sleep(Duration::from_millis(200));
                self.now()[before..].ends_with("dddd")
            },
            || self.now(),
        );
    }

    fn now(&self) -> String {
        String::from_utf8(fs::read(&self.file).unwrap()).unwrap()
    }

    /// What `act` types, up to this ending.
    fn after(&self, act: impl FnOnce(), ending: &str) -> String {
        let before = self.now().len();
        act();
        let new = || self.now()[before..].to_owned();
        until(&format!("{ending:?}"), || new().ends_with(ending), || format!("{:?}", new()));
        new()
    }
}

fn pasted(typed: &str) -> PathBuf {
    let path = typed.strip_prefix("\x1b[200~").and_then(|path| path.strip_suffix("\x1b[201~"));
    assert!(path.is_some(), "{typed:?}");
    let path = path.unwrap();
    assert!(!path.replace("\\ ", "").contains(' '), "one path: {path}");
    path.replace('\\', "").into()
}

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

    // A clipboard with no file is pasted as in any tab.
    app.say("copy word");
    assert_eq!(program.after(|| app.press("9 v", "command"), END), "\x1b[200~word\x1b[201~");
    assert_eq!(program.after(|| app.press("9 v", "control"), "\x16"), "\x16");
    let film = app.folder.join("film.mov");
    fs::File::create(&film).unwrap().set_len(1_000_000_001).unwrap(); // which takes no room
    for (what, why) in [(&app.folder.clone(), "a folder stays here"), (&film, "and so does what nobody would wait for")]
    {
        app.say(&format!("drop {}", what.display()));
        assert_eq!(program.after(|| app.say("keys s"), "s"), "s", "{why}");
    }
    // Command V pastes any file, and Control V only pictures.
    let keys = app.folder.join("keys.txt");
    fs::write(&keys, PICTURE).unwrap();
    app.say(&format!("copy-file {}", keys.display()));
    assert_eq!(program.after(|| app.press("9 v", "control"), "\x16"), "\x16");
    assert_eq!(there.files().len(), paths.len());
    paths.push(whole(&program.after(|| app.press("9 v", "command"), END), "keys.txt"));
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
    editor.after(|| app.say("keys ."), ".");

    let program = Typed::in_front(&mut app, "claude");
    pasted(&program.after(|| app.press("9 v", "control"), END));
    program.after(|| app.say("keys !"), "!");
    program.until_known(&mut app);
    assert_eq!(
        program.after(|| app.press("9 v", "control"), "\x16"),
        "\x16",
        "the editor that it opened has the keyboard"
    );
    program.after(|| app.say("keys ."), ".");
    program.until_known(&mut app);
    pasted(&program.after(|| app.press("9 v", "control"), END));

    app.press("18 1", "command");
    app.until_the_shell_answers();
    let program = Typed::in_front(&mut app, "claude");
    app.press("9 v", "command");
    assert_eq!(program.after(|| app.press("9 v", "control"), "\x16"), "\x16", "it finds the picture by itself");
    app.say(&format!("copy-file {}", picture.display()));
    assert_eq!(pasted(&program.after(|| app.press("9 v", "command"), END)), picture);
    assert_eq!(pasted(&program.after(|| app.say(&format!("drop {}", picture.display())), END)), picture);
    assert_eq!(there.files().len(), 3);
}

/// The picture was pasted there, and what was typed after it too. The one beside it hears what is typed in it.
#[test]
fn a_picture_on_its_way_goes_where_it_was_pasted_though_its_user_went_to_the_shell_beside_it() {
    let (mut app, there, picture) = open("aside");
    there.split(1);
    let whole = app.columns();
    until("they come together", || app.columns() < whole.div_ceil(2) + 1, String::new);
    let program = Typed::in_front(&mut app, "claude");
    app.say(&format!("copy-picture {}", picture.display()));
    there.be_slow(true);
    app.press("9 v", "control");
    app.say("keys first");
    app.say("prefix 124 \u{f703}");
    app.until_panes("the one beside it", &[1, far(1, 2)]);
    app.place();
    let typed = program.after(|| there.be_slow(false), "first");
    pasted(typed.strip_suffix("first").unwrap());
    assert_eq!(app.panes(), [1, far(1, 2)], "and the keyboard stays where its user went");
}

/// The same, as text that runs nothing.
const AS_TEXT: &str = "look\x1b[200~\nand more\x1b[201~";

#[test]
fn what_is_typed_waits_for_the_picture_and_whoever_gives_up_leaves_nothing_there() {
    let (mut app, there, picture) = open("wait");
    let program = Typed::in_front(&mut app, "claude");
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

    there.be_slow(true);
    let before = there.files().len();
    let gone = || there.files().len() == before;
    let begin = |app: &mut App| {
        app.press("9 v", "control");
        app.say("text look");
        app.say("keys and more");
        until("it's on its way", || there.files().len() > before, || format!("{:?}", there.files()));
    };
    begin(&mut app);
    assert_eq!(program.after(|| app.press("53 \u{1b}", ""), END), AS_TEXT, "all of it, and no Enter");
    until("nothing is left of it", gone, || format!("{:?}", there.files()));

    begin(&mut app);
    assert_eq!(program.after(|| app.press("8 c", "control"), "\x03"), "\x03", "as a terminal does");
    until("nothing is left of it", gone, || format!("{:?}", there.files()));

    begin(&mut app);
    let start = Instant::now();
    assert_eq!(program.after(|| (), END), AS_TEXT);
    assert!(start.elapsed() > Duration::from_secs(10), "{:?}", start.elapsed());
    until("nor of this one", gone, || format!("{:?}", there.files()));
    assert_eq!(program.after(|| app.say("keys s"), "s"), "s", "and all is as before");
}

#[test]
fn what_was_typed_before_a_cut_comes_once_there_is_a_way() {
    let (mut app, there, picture) = open("kept");
    let program = Typed::in_front(&mut app, "claude");
    app.say(&format!("copy-picture {}", picture.display()));
    there.be_slow(true);
    app.press("9 v", "control");
    app.say("text look");
    app.say("keys and more");
    until("it's on its way", || there.files().len() == 1, || format!("{:?}", there.files()));
    let before = program.now();
    there.cut();
    until("nothing is left of it", || there.files().is_empty(), || format!("{:?}", there.files()));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(program.now(), before);
    there.be_slow(false);
    assert_eq!(program.after(|| there.mend(), END), AS_TEXT);
    pasted(&program.after(|| app.press("9 v", "control"), END));
}
