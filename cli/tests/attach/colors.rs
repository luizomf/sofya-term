//! What the commands print is painted for whoever looks at it, and for nobody else: into a pipe, and for somebody who
//! wants no color, it's the same bytes as ever.

use std::process::{Command as Plain, Stdio};

use super::*;

/// What a terminal is told to paint, and to stop.
const PAINT: &str = "\x1b[";

impl Home {
    /// What a command leaves in a terminal, as the terminal gets it, and its exit code.
    fn seen(&self, line: &[&str], variables: &[(&str, &str)]) -> (String, Option<i32>) {
        let with = |command: Command| variables.iter().fold(command, |command, (name, value)| command.env(name, value));
        let mut outer = self.type_with(line, [200, 50], with);
        let code = outer.end();
        outer.settle();
        (String::from_utf8(outer.log.clone()).unwrap().replace("\r\n", "\n"), code)
    }

    /// The same into a pipe, as a script has it: what was printed, and what was said of an error.
    fn piped(&self, line: &[&str]) -> (String, String) {
        let mut command = Plain::new(env!("CARGO_BIN_EXE_sofya-cli"));
        command.args(line).env("SOFYA_STATE_DIR", &self.folder).env("HOME", &self.folder);
        command.env_remove("SOFYA_PANE").env_remove("NO_COLOR").env("TERM", "xterm-256color");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = sofya_kernel::output(&mut command).unwrap();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    }
}

/// Without what a terminal was told to paint.
fn bare(painted: &str) -> String {
    let mut left = painted;
    let mut bare = String::new();
    while let Some((before, after)) = left.split_once(PAINT) {
        bare.push_str(before);
        left = after.split_once('m').expect(painted).1;
    }
    bare + left
}

#[test]
fn a_help_has_its_names_bold_and_its_titles_dim_only_for_whoever_looks_at_it() {
    let home = Home::new("help-colors");
    for line in [&["--help"][..], &["help", "agents"], &["type", "--help"], &["help", "commands"]] {
        let (plain, error) = home.piped(line);
        assert!(!plain.contains('\x1b') && plain.len() > 400 && error.is_empty(), "{line:?}: {plain}{error}");
        let (seen, code) = home.seen(line, &[]);
        assert_eq!((bare(&seen), code), (plain.clone(), Some(0)), "{line:?}: not a letter more, nor one less");
        assert!(seen.matches(PAINT).count() > 20, "{line:?}: {seen:?}");
        for refusal in [[("NO_COLOR", "1")], [("TERM", "dumb")]] {
            assert_eq!(home.seen(line, &refusal).0, plain, "{line:?} with {refusal:?}");
        }
        assert_eq!(home.seen(line, &[("NO_COLOR", "")]).0, seen, "{line:?}: an empty one refuses nothing");
    }
    let (help, _) = home.seen(&["--help"], &[]);
    assert!(
        help.contains("\n\x1b[2mSessions and windows\x1b[m\n  \x1b[1mlist-sessions\x1b[m         list the"),
        "{help:?}"
    );
    let (agents, _) = home.seen(&["help", "agents"], &[]);
    assert!(
        agents.contains(
            "\n  \x1b[2m$\x1b[m \x1b[1msofya type -t %17 --enter 'just test'\x1b[m\n  \x1b[2mended 0\x1b[m\n"
        )
    );
}

#[test]
fn a_list_has_what_matters_less_dim_and_how_an_agent_is_in_the_color_of_the_panel() {
    let home = Home::new("list-colors");
    let says = |state: &str| format!(r"printf '\033]7501;state={state}:app=agent\a'; sleep 60");
    let asks = home.open("asks", &["/bin/sh", "-c", &says("blocked:kind=permission:msg=cm0gLXJmIGJ1aWxk")]);
    let done = home.open("done", &["/bin/sh", "-c", &says("done")]);
    let works = home.open("works", &["/bin/sh", "-c", &says("working")]);
    let runs = home.open("runs", &["/bin/sh", "-c", "sleep 60"]);
    let all = ["list-windows", "-a"];
    home.wait_until("each says how it is", || {
        let (said, _) = home.piped(&all);
        said.contains(": blocked permission rm -rf build\n")
            && said.contains(": done\n")
            && said.matches(": working\n").count() == 2
    });
    // A program has another name for a moment after it starts, so the two are read while the list stands still.
    let read = || {
        let (plain, _) = home.piped(&all);
        let (seen, code) = home.seen(&all, &[]);
        (home.piped(&all).0 == plain).then_some((plain, seen, code))
    };
    let (plain, seen, code) = (0..50).find_map(|_| read()).expect("the list never stood still");
    assert_eq!((bare(&seen), code), (plain.clone(), Some(0)));
    for (pane, how) in [
        (asks, "\x1b[33mblocked\x1b[m permission rm -rf build"),
        (done, "\x1b[32mdone\x1b[m"),
        (works, "\x1b[34mworking\x1b[m"),
    ] {
        let line = seen.lines().find(|line| line.contains(&format!("%{pane} "))).expect(&seen);
        assert!(
            line.contains(&format!(" \x1b[2m%{pane} awake\x1b[m ")) && line.ends_with(&format!(": {how}")),
            "{line:?}"
        );
    }
    // A command that runs is working too, and only an agent has a color for it, as in the panel.
    let line = seen.lines().find(|line| line.contains(&format!("%{runs} "))).expect(&seen);
    assert!(line.ends_with(": working"), "{line:?}");
    assert_eq!(home.seen(&all, &[("NO_COLOR", "1")]).0, plain);

    let sessions = home.seen(&["ls"], &[]).0;
    assert!(sessions.contains("asks\x1b[2m: 1 window, 1 awake\x1b[m\n"), "{sessions:?}");
    assert_eq!(bare(&sessions), home.piped(&["ls"]).0);
    // What a script asks for by its names has no color, whoever looks.
    let format = ["list-windows", "-a", "-F", "#{pane_id} #{pane_status}"];
    assert_eq!(home.seen(&format, &[]).0, home.piped(&format).0);
}

#[test]
fn an_error_is_painted_where_it_is_read_and_says_the_same_to_a_script() {
    let home = Home::new("error-colors");
    let wrong = ["kill-window", "-x"];
    let (out, error) = home.piped(&wrong);
    assert_eq!((&*out, &*error), ("", "sofya: kill-window doesn't know -x; sofya kill-window --help says how\n"));
    let (seen, code) = home.seen(&wrong, &[]);
    assert_eq!(code, Some(2));
    assert_eq!(
        seen,
        "\x1b[2msofya:\x1b[m kill-window doesn't know -x; \x1b[1msofya kill-window --help\x1b[m says how\n"
    );
    assert_eq!(home.seen(&wrong, &[("NO_COLOR", "1")]).0, error);
    // It goes by where the error is read, and not by where the rest would be printed.
    let mut alone = home.type_with(&wrong, SIZE, |command| command.stdout(Stdio::null()));
    assert_eq!(alone.end(), Some(2));
    alone.settle();
    assert_eq!(String::from_utf8(alone.log.clone()).unwrap().replace("\r\n", "\n"), seen);
    // So does the help that a `sofya` with nothing after it prints there.
    let (_, help) = home.piped(&[]);
    let mut alone = home.type_with(&[], SIZE, |command| command.env("SOFYA_PANE", "1").stdout(Stdio::null()));
    assert_eq!(alone.end(), Some(2));
    alone.settle();
    let seen = String::from_utf8(alone.log.clone()).unwrap().replace("\r\n", "\n");
    assert!(seen.contains("\x1b[1m") && bare(&seen) == help && help.starts_with("Sofya Term: "), "{seen:?}");
}

#[test]
fn a_session_that_somebody_looks_at_says_so_in_plain_letters() {
    let home = Home::new("attached-colors");
    home.open("a", &["/bin/sh", "-c", "echo there; sleep 60"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    assert_eq!(home.piped(&["ls"]).0, "a: 1 window, 1 awake (attached)\n");
    assert_eq!(home.seen(&["ls"], &[]).0, "a\x1b[2m: 1 window, 1 awake\x1b[m (attached)\n");
}
