//! A bash that marks its commands: what a window hears from it, and that it's otherwise still its user's.

use std::process::Command;

use super::*;

const TWO_LINES: &str = "PS0='\\e]133;C\\a'\nPS1='\\[\\e]133;D;$?\\a\\e]133;A\\a\\]'$PS1'\\[\\e]133;B\\a\\]'\n";

/// Has pasted text marked and asks for the keys, and then runs something before its prompt, as a bash with ble.sh.
const EDITOR: &str = r#"stty raw -echo; exec 2</dev/tty; set -m
while :; do
  printf "\033[?2004h$keys"
  keys='\033[>1u' # before the first prompt it didn't know yet whether the terminal has them
  read -r -t 1 -n 1 # the server sees who asked
  (printf '\033]133;D;0\007\033]133;A\007'; sleep 0.2)
  printf '\r\n%% '
  read -r -n 100 line # letter by letter, up to the Enter
  line=${line#$'\033[200~'}
  printf '\033[?2004l\033[<u\r\n\033]133;C\007'
  eval "${line%$'\033[201~'}"
done"#;

/// All that can be seen of a shell, except what is ours or differs from one shell to the next, as the numbers that systemd
/// gives each.
const LOOK: &str = r#"{ echo "$- $0 $# $SHLVL"; set -o; shopt; trap; alias; declare -F; bind -v; bind -p; umask; env; sh -c env
declare -p; } 2>&1 | grep -Ev '(SOFYA_PANE|OSC7577_TOKEN)=|^declare -[a-zA-Z-]+ (BASHPID|PPID|S?RANDOM|EPOCH.*|SECONDS|_|LINENO|PROMPT_COMMAND|PS0|PS2|systemd_osc_context_[a-z]+_id)='"#;

/// A bash that is new enough to mark. macOS only has an old one.
fn new_bash() -> Option<&'static str> {
    ["/bin/bash", "/opt/homebrew/bin/bash", "/usr/local/bin/bash"].into_iter().find(|bash| {
        let is_new = "((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 501))";
        Command::new(bash).args(["--norc", "-c", is_new]).status().is_ok_and(|status| status.success())
    })
}

/// A home with this `.bash_profile`.
fn home(name: &str, profile: &str) -> Home {
    let home = Home::new(name);
    fs::write(home.folder.join(".bash_profile"), profile).unwrap();
    fs::write(home.folder.join(".profile"), "echo it only reads the first > wrong\n").unwrap();
    home
}

/// What is in this file, once a whole line is there: a shell makes the file before it writes.
fn until_there(file: &Path) -> String {
    let end = Instant::now() + PATIENCE;
    loop {
        match fs::read_to_string(file) {
            Ok(text) if text.ends_with('\n') => return text,
            _ => assert!(Instant::now() < end, "there's no {}", file.display()),
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_bash_says_when_a_command_is_over_with_nothing_to_set_up() {
    let Some(bash) = new_bash() else { return };
    // Common setups, where the prompt is made again each time.
    for (name, profile) in [
        ("plain", "PS1='$ '"),
        ("prompt", "PROMPT_COMMAND='PS1=\"$? ${PIPESTATUS[*]} $ \"'"),
        ("strict", "set -u; alias builtin=false local=false printf=false source=false; PS1='$ '"),
        ("lines", TWO_LINES),
    ] {
        let home = home(&format!("bash-{name}"), profile);
        let pane = home.open_in(bash, &[], &[]);
        let mut talk = home.talk(pane);
        for (line, stop, said) in [
            ("echo one; (exit 7)", Stop::Ended(7), "one"),
            ("echo -n two", Stop::Ended(0), "two"),
            ("no-such-thing 2> /dev/null", Stop::Ended(127), ""),
            ("false | true; echo ${PIPESTATUS[*]}", Stop::Ended(0), "1 0"),
        ] {
            assert_eq!(talk.give(line), stop, "{name}: {line}");
            assert_eq!(talk.capture(Part::Output), said, "{name}: {line}");
        }
    }
}

/// The user's files may have the shell end, or run a trap, when a command fails. Ours may never cause that, or the
/// shell ends as soon as it opens.
#[test]
fn a_bash_that_ends_at_a_failure_opens() {
    let Some(bash) = new_bash() else { return };
    for (name, profile) in [
        ("errexit", "set -e; PS1='$ '"),
        ("errtrap", "set -E; trap 'echo it failed > ~/failed' ERR; PS1='$ '"),
        ("nounset", "set -u; unset PS0 PS2; PS1='$ '"),
    ] {
        let home = home(&format!("bash-{name}"), profile);
        let pane = home.open_in(bash, &[], &[]);
        let mut talk = home.talk(pane);
        assert_eq!(talk.give("echo $-"), Stop::Ended(0), "{name}");
        assert!(talk.capture(Part::Output).contains(['e', 'E', 'u']), "{name}: it's still as they said");
        assert!(!home.folder.join("failed").exists(), "{name}");
    }
}

/// If one of the user's was removed, the list has a gap. Ours goes after the last one, and replaces none.
#[test]
fn a_bash_keeps_all_that_runs_before_a_prompt() {
    let Some(bash) = new_bash() else { return };
    let home = home("bash-gaps", "PS1='$ '; PROMPT_COMMAND=([0]=: [3]=: [4]='echo it runs > ~/kept')");
    let pane = home.open_in(bash, &[], &[]);
    assert_eq!(home.talk(pane).give("echo one"), Stop::Ended(0));
    assert_eq!(until_there(&home.folder.join("kept")), "it runs\n");
}

/// bash would run another line, or say that there's no such event and mark nothing. Then a wait would never end.
#[test]
fn a_bash_gets_no_line_that_it_would_take_for_its_history() {
    let Some(bash) = new_bash() else { return };
    let home = home("bash-history", "PS1='$ '");
    let pane = home.open_in(bash, &[], &[]);
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("echo one"), Stop::Ended(0));
    for line in ["echo two!!", "echo a!b", "^one^two"] {
        let refused = talk.write(line_of(line));
        assert!(matches!(&refused, Reply::Failed(why) if why.contains("its history")), "{line}: {refused:?}");
    }
    assert_eq!(talk.give("echo 'a!b' wow! \"$!\""), Stop::Ended(0), "none of these is for the history");
    assert_eq!(talk.capture(Part::Output), "a!b wow!");
    assert_eq!(talk.give("set +H"), Stop::Ended(0));
    assert_eq!(talk.give("echo a!b"), Stop::Ended(0), "and now none is");
    assert_eq!(talk.capture(Part::Output), "a!b");
    assert!(!talk.capture(Part::Rows([None, None])).contains("two"), "nothing of what was refused got there");
}

/// Our file resets one of them if it only comes from POSIX mode, and may not do so here.
#[test]
fn a_bash_keeps_the_options_that_its_environment_gives_it() {
    let Some(bash) = new_bash() else { return };
    let home = home("bash-options", TWO_LINES);
    let pane = home.open_in(bash, &[], &[("BASHOPTS", "inherit_errexit".as_ref())]);
    assert_eq!(home.talk(pane).give("shopt -q inherit_errexit"), Stop::Ended(0));
}

#[test]
fn a_bash_that_ran_nothing_says_no_code() {
    let Some(bash) = new_bash() else { return };
    let home = home("bash-idle", "PS1='$ '\nfalse\n");
    let pane = home.open_in(bash, &[], &[]);
    let mut talk = home.talk(pane);
    assert_eq!(talk.stop(), Stop::Idle, "the end of its own files is no command's");
    assert!(matches!(talk.write(line_of("echo 'open")), Reply::Typed(_)));
    talk.ask(&Request::Wait(Until::Stop));
    let open = talk.hear();
    assert!(matches!(&open, Reply::Failed(why) if why.contains("the rest of a line")), "{open:?}");
}

/// When the width changes bash only draws the last line of its prompt again, and those above have to stay.
#[test]
fn a_bash_has_one_whole_prompt_after_the_width_changes() {
    let Some(bash) = new_bash() else { return };
    let home = home("bash-width", "PS1='above\\n$ '");
    let pane = home.open_in(bash, &[], &[]);
    let mut window = home.talk(pane);
    window.attach(SIZE);
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("echo said"), Stop::Ended(0));
    home.wait_to_see(pane, "said\nabove\n$");
    window.ask(&Request::Text("a line begun".into()));
    home.wait_to_see(pane, "$ a line begun");
    let before = talk.capture(Part::Rows([None, None]));
    for cols in [100, 60, 120, SIZE.cols] {
        window.ask(&Request::Resize(Size { cols, ..SIZE }));
        thread::sleep(Duration::from_millis(400));
    }
    assert_eq!(before.trim_end(), "above\n$ echo said\nsaid\nabove\n$ a line begun");
    assert_eq!(talk.capture(Part::Rows([None, None])), before);
}

/// Compared with one without marks that has the same files.
#[test]
fn a_bash_that_marks_its_commands_is_the_one_of_its_user() {
    let Some(bash) = new_bash() else { return };
    let much = "PS1='$ '; set -o vi; shopt -s histappend; alias ll=ls; set -- a b; HISTFILE=~/mine; f() { :; }; false";
    let traps = "trap 'last=$BASH_COMMAND' DEBUG; trap 'echo bye > ~/bye' EXIT; trap : ERR USR1; set -uT";
    let profiles = [
        ("none", ""),
        ("much", much),
        ("traps", traps),
        ("exported", "export PROMPT_COMMAND='echo mine' PS1='$ '"),
        ("fixed", "readonly PROMPT_COMMAND=true"),
        ("two", TWO_LINES),
    ];
    thread::scope(|scope| {
        for (name, profile) in profiles {
            scope.spawn(move || {
                let home = home(&format!("bash-{name}"), profile);
                fs::write(home.folder.join("look"), LOOK).unwrap();
                fs::write(home.folder.join(".bash_logout"), "history > ~/history\n").unwrap();
                let [plain, told] = [&[bash, "-l"][..], &[]].map(|command| home.see(bash, command));
                let only = |these: &[String], those: &[String]| -> Vec<_> {
                    these.iter().filter(|line| !those.contains(line)).cloned().collect()
                };
                assert!(plain.len() > 200, "{name}: {plain:?}");
                assert_eq!((only(&plain, &told), only(&told, &plain)), (vec![], vec![]), "{name}");
                assert_eq!(plain, told, "{name}: in the same order");
                assert!(!home.folder.join("wrong").exists(), "{name}");
            });
        }
    });
}

impl Home {
    /// All that can be seen of a bash, and what it leaves behind, which this also deletes for the next one.
    fn see(&self, bash: &str, command: &[&str]) -> Vec<String> {
        let pane = self.open_in(bash, command, &[("ENV", "/dev/null".as_ref()), ("MAILCHECK", "7".as_ref())]);
        let last = "echo \"${PROMPT_COMMAND-none}\" $? >> looked";
        for line in ["echo $$ > shell", "(exit 3)", ". ./look > looking; mv looking looked", last, "logout"] {
            self.talk(pane).write(Typing { awaited: false, ..line_of(line) });
            thread::sleep(Duration::from_millis(300)); // the one without marks doesn't tell when it's done
        }
        let end = Instant::now() + PATIENCE;
        let shell = until_there(&self.folder.join("shell")).trim().parse().unwrap();
        let shell = rustix::process::Pid::from_raw(shell).unwrap();
        while rustix::process::test_kill_process(shell).is_ok() {
            assert!(Instant::now() < end, "it never ended");
            thread::sleep(Duration::from_millis(10));
        }
        let mut seen = vec![];
        for name in ["shell", "looked", "history", ".bash_history", "mine", "bye"] {
            let file = self.folder.join(name);
            let text = fs::read_to_string(&file).unwrap_or_else(|_| "there's none".into());
            let _ = fs::remove_file(&file);
            if name == "shell" {
                continue;
            }
            seen.extend(text.lines().map(|line| format!("{name}: {line}")));
        }
        seen
    }
}

/// The one of macOS never reads our file, and has to start as usual.
#[test]
fn an_old_bash_is_left_as_it_is() {
    let home = home("bash-old", "PS1='$ '; echo read > read\n");
    let old = home.folder.join("bash");
    let script = "#!/bin/sh\n[ \"$1\" != --version ] || { echo 'GNU bash, version 5.0.18(1)-release'; exit; }\n\
                  echo \"$* ${ENV-none}\" > asked; exec /bin/bash \"$@\"\n";
    fs::write(&old, script).unwrap();
    fs::set_permissions(&old, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    home.open_in(old.to_str().unwrap(), &[], &[]);
    assert_eq!(until_there(&home.folder.join("read")), "read\n");
    assert_eq!(until_there(&home.folder.join("asked")), "-l none\n");
}

/// If it lost what it asked for, each line would first wait for a prompt that takes pasted text, up to 10 s.
#[test]
fn a_bash_with_an_editor_of_its_own_takes_one_line_after_another() {
    let home = Home::new("bash-editor");
    fs::write(home.folder.join("editor"), EDITOR).unwrap();
    let mut talk = home.talk(home.open(&["/bin/bash", "editor"]));
    for line in ["echo one", "echo two", "echo three"] {
        talk.see_prompt();
        let began = Instant::now();
        assert!(matches!(talk.write(line_of(line)), Reply::Typed(_)), "{line}");
        assert!(began.elapsed() < Duration::from_secs(8), "{line}: it waited for the prompt that was there");
        assert_eq!(talk.stop(), Stop::Ended(0), "{line}");
    }
}
