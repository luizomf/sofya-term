//! The word of a `sofya` at the end of an ssh comes with the ssh that it came by only if somebody logged in by that
//! one. The window takes the way there from it, and goes on as a tab of that machine: see `sofya_panes::ssh`.

use std::ffi::OsString;

use super::*;

/// A program with the name of ssh. As one that somebody logged in by, it takes each key of its terminal as it comes, if
/// it has one to read. Then it prints what the `sofya` of that machine would, with the word in `$WORD`, and stays for
/// a second.
const SSH: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <termios.h>
#include <unistd.h>
int main(void) {
    struct termios before, keys;
    int reads = !tcgetattr(0, &before);
    if (reads) { keys = before; cfmakeraw(&keys); tcsetattr(0, TCSANOW, &keys); }
    printf("\033]7501;state=clear:id=sofya/come/%s\007", getenv("WORD"));
    fflush(stdout);
    sleep(1);
    if (reads) tcsetattr(0, TCSANOW, &before);
}
"#;

/// A job with an ssh in it once gave its window to the machine at the end of that ssh, which only has to print the
/// word: a script, an ssh with a command, as the one of an `rsync`, and one that reads a file in place of the keys.
#[test]
fn only_an_ssh_that_somebody_logged_in_by_is_named_with_the_word_that_came_by_it() {
    let server = Server::start_as("asks", &[], |server| {
        at_home(server);
        server.env("SHELL", "/bin/bash").env("PS1", "$ ");
    });
    let (source, ssh) = (server.home.join("ssh.c"), server.home.join("ssh"));
    fs::write(&source, SSH).unwrap();
    assert!(sofya_kernel::output(Command::new("cc").arg("-o").arg(&ssh).arg(source)).unwrap().status.success());
    let mut window = server.window();
    window.see("$");
    for (word, line, is_login) in [
        ("a1", "./ssh box", true),
        ("a2", "./ssh -p 22 me@box", true),
        ("a3", "./ssh box pg_dump db", false),
        ("a4", "/bin/sh -c './ssh box; true'", false),
        ("a5", "./ssh box | cat", false),
        ("a6", "./ssh box < /dev/null", false),
        ("a7", "./ssh -N box", false),
        ("a8", "./ssh -t box sofya", true),
    ] {
        window.type_in(&format!("WORD={word} {line}\r"));
        let end = Instant::now() + PATIENCE;
        let named = loop {
            assert!(Instant::now() < end, "no word came by: {line}");
            match window.hear() {
                Some(Reply::Asks { token, ssh }) if token == word => break ssh,
                Some(Reply::Screen(screen)) => window.frame.apply(*screen),
                _ => {}
            }
        };
        let words: Vec<OsString> = line.split(' ').map(Into::into).collect();
        assert_eq!(named, is_login.then_some(words), "{line}");
        thread::sleep(Duration::from_millis(1500)); // until the shell is in front again
    }
}

/// A program that prints a name and its own, and that name again as a link of its own, and stays.
const STAYS: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int main(int count, char **words) {
    printf("b.rs by %s \033]8;;file://%s/b.rs\033\\link\033]8;;\033\\\n", words[0], getenv("PWD"));
    fflush(stdout);
    sleep(60);
}
"#;

/// The file is on the other machine.
#[test]
fn a_path_at_the_end_of_an_ssh_is_no_link() {
    let server = Server::start_as("ssh-paths", &[], |server| {
        at_home(server);
        server.env("SHELL", "/bin/bash").env("PS1", "$ ");
    });
    let source = server.home.join("stays.c");
    fs::write(&source, STAYS).unwrap();
    fs::write(server.home.join("b.rs"), "").unwrap();
    for name in ["ssh", "other"] {
        let built =
            sofya_kernel::output(Command::new("cc").arg("-o").arg(server.home.join(name)).arg(&source)).unwrap();
        assert!(built.status.success(), "{built:?}");
    }
    let mut window = server.window();
    window.see("$");
    for (name, is_link) in [("./other", true), ("./ssh", false)] {
        window.type_in(&format!("{name} box\r"));
        let printed = format!("b.rs by {name} link");
        window.see(&printed);
        let row = window.frame.text().lines().position(|line| line == printed).unwrap();
        for col in [1, printed.len() - 1] {
            window.ask(&Request::FindAny([col, row].map(|number| number.try_into().unwrap())));
            let link = loop {
                if let Some(Reply::Link(link)) = window.hear() {
                    break link;
                }
            };
            assert_eq!(link.is_some(), is_link, "{name}, {col}");
        }
        window.type_in("\u{3}");
        window.wait(|screen| screen.trim_end().ends_with('$'), "the prompt");
    }
}
