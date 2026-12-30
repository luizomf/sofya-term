//! What programs draw is there as the server has it.

use super::*;

/// None if it's not on this machine.
pub fn found(program: &str) -> Option<()> {
    let found = env::split_paths(&env::var_os("PATH")?).any(|folder| folder.join(program).exists());
    if !found {
        eprintln!("there's no {program} here, and nothing was seen of it");
    }
    found.then_some(())
}

/// Text with words of many colors, wide letters and long lines.
fn file(home: &Home) -> String {
    let path = home.folder.join("some.rs");
    let lines = (0..400).map(|line| {
        format!("fn number_{line}() -> &'static str {{ \"日本 {line} é\" }} // {}\n", "x".repeat(line % 90))
    });
    fs::write(&path, lines.collect::<String>()).unwrap();
    path.to_str().unwrap().into()
}

#[test]
fn a_pager_goes_up_and_down() {
    let home = Home::new("less");
    let pane = home.open("a", &["less", "-R", &file(&home)]);
    let mut outer = home.attach("a", SIZE);
    outer.see("number_0()");
    home.compare(pane, &mut outer, "at the start");
    for keys in [&b" "[..], b"  ", b"j", b"k", b"G", b"b", b"/number_77\r"] {
        outer.say(keys);
        home.compare(pane, &mut outer, &keys.escape_ascii().to_string());
    }
}

/// The server goes back to the screen of the shell by itself, with no word of the program that it does.
#[test]
fn a_program_that_is_killed_leaves_what_was_there_before_it() {
    let home = Home::new("killed");
    file(&home);
    let pane = home.open("a", &[]);
    let mut outer = home.attach("a", SIZE);
    outer.see("$");
    // Not every `less` takes the whole screen, and what counts here is that something did.
    let pager =
        r"echo $$ > number; stty raw -echo; printf '\033[?1049h\033[H'; cat some.rs; printf ':\033[K'; read -r line";
    fs::write(home.folder.join("pager"), pager).unwrap();
    outer.say(b"echo bef''ore; sh pager\r");
    outer.see("number_399()");
    let number = fs::read_to_string(home.folder.join("number")).unwrap();
    kill_process(Pid::from_raw(number.trim().parse().unwrap()).unwrap(), Signal::KILL).unwrap();
    outer.until("the screen of the shell", |outer| outer.text().contains("\nbefore\n"));
    assert!(!outer.text().contains("number_399()"), "{}", outer.text());
    home.compare(pane, &mut outer, "after it");
}

#[test]
fn an_editor_looks_as_it_should() {
    let Some(()) = found("nvim") else { return };
    let home = Home::new("nvim");
    let settings = "syntax on | set termguicolors number cursorline laststatus=2 mouse=a";
    let pane = home.open("a", &["nvim", "-u", "NONE", "-i", "NONE", "-n", "-c", settings, &file(&home)]);
    let mut outer = home.attach("a", SIZE);
    outer.see("number_0()");
    home.compare(pane, &mut outer, "at the start");
    for keys in [&b"\x04"[..], b"i\x1b[200~pasted \xf0\x9f\x91\x8b\x1b[201~\x1b", b":vsplit\r", b"G", b"gg", b"Vjj"] {
        outer.say(keys);
        home.compare(pane, &mut outer, &keys.escape_ascii().to_string());
    }
    outer.resize([51, 17]);
    home.compare(pane, &mut outer, "smaller");
}

#[test]
fn a_program_that_redraws_all_the_time_does_too() {
    let Some(()) = found("htop") else { return };
    let home = Home::new("htop");
    // Every 10 seconds, or the two would be of different moments.
    let pane = home.open("a", &["htop", "-d", "100"]);
    let mut outer = home.attach("a", [100, 30]);
    outer.see("Load average");
    home.compare(pane, &mut outer, "at the start");
    outer.say(b"\x1b[B\x1b[B\x1bOQ");
    home.compare(pane, &mut outer, "with its settings open");
}

#[test]
fn a_flood_ends_as_the_server_has_it() {
    let home = Home::new("flood");
    let pane = home.open("a", &[]);
    let mut outer = home.attach("a", SIZE);
    outer.see("$");
    outer.say(b"i=0; while [ $i -lt 30000 ]; do echo \"line $i of it\"; i=$((i+1)); done; echo o''ver\r");
    outer.see("over");
    home.compare(pane, &mut outer, "after it");
}

/// Everything that a cell may have, and characters that terminals don't agree on.
const LOOKS: &str = "\x1b[H\x1b[2J\
    \x1b[1mbold\x1b[0m \x1b[2mfaint\x1b[0m \x1b[3mitalic\x1b[0m \x1b[7minverse\x1b[0m \x1b[8mhidden\x1b[0m \x1b[9mstruck\x1b[0m \x1b[53mover\x1b[0m\r\n\
    \x1b[4m one\x1b[0m \x1b[4:2mtwo\x1b[0m \x1b[4:3mcurly\x1b[0m \x1b[4:4mdots\x1b[0m \x1b[4:3;58:2::255:0:9mred\x1b[0m \x1b[4;58:5:2mgreen\x1b[0m\r\n\
    \x1b[31mred\x1b[92mgreen\x1b[38;5;208morange\x1b[38;2;1;2;3mdark\x1b[0m\x1b[44mblue\x1b[103mbright\x1b[48;5;240mgrey\x1b[48;2;90;10;20mown\x1b[K\x1b[0m\r\n\
    \x1b[7;31mred on it\x1b[0m \x1b[7;44minverse blue\x1b[0m\r\n\
    |日本語|한국어|👋|👨‍👩‍👧‍👦|❤️|❤|🕯️|🕯|🇧🇷|👍🏽|é|e\u{301}|ｶ|\u{e0b0}|⏺|✻|─│┌|\r\n\
    👨‍👩‍👧‍👦👨‍👩‍👧‍👦 after them 🇧🇷🇧🇷 and more\r\n\
    \x1b]8;;https://example.com\x1b\\a link\x1b]8;;\x1b\\\r\n\
    \x1b[79Gab\x1b[79G👋\r\n\x1b[5 qend";

#[test]
fn every_look_and_every_character_is_there() {
    let home = Home::new("looks");
    fs::write(home.folder.join("looks"), LOOKS).unwrap();
    let pane = home.open("a", &["/bin/sh", "-c", "cat looks; while read -r x; do printf '\\033[3;5H%s' \"$x\"; done"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("end");
    home.compare(pane, &mut outer, "at once");
    outer.say("x👋y\r".as_bytes());
    home.compare(pane, &mut outer, "with some of it written over");
}

#[test]
fn it_has_the_size_of_the_terminal_whatever_that_becomes() {
    let home = Home::new("size");
    let pane = home.open(
        "a",
        &["/bin/sh", "-c", "seq 1 90 | paste -sd ' ' -; trap 'stty size' WINCH; while :; do sleep 0.02; done"],
    );
    let mut outer = home.attach("a", [33, 9]);
    outer.see("9 33");
    home.compare(pane, &mut outer, "smaller than it was");
    for size in [[90, 30], [30, 30], [12, 3], [200, 50]] {
        outer.resize(size);
        outer.see(&format!("{} {}", size[1], size[0]));
        home.compare(pane, &mut outer, &format!("{size:?}"));
    }
}
