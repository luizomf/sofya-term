//! What a program that was killed had taken for itself: the whole screen, and the keys in its own terms. The shell gets
//! both back, with no more of what was on that screen than its last words, and nobody else loses them.

use super::*;

/// Takes the whole screen and all that comes with it, and is killed in the middle of a sequence once it gets a byte. The
/// shell says which command that was, as it was typed: so the scripts here have it in a variable.
const EDITOR: &str = r#"printf "\033[?1049h\033[>1u\033[>4;2m\033[?1;1000;1006;2004h\033[5;8r\033[?25l"
    printf "\033[2;1Hediting"; dd bs=1 count=1 2>/dev/null >&2; printf "\033[38;5"; kill -9 $$"#;
/// A shell at its prompt, which shows the next five bytes that it gets. It may be so quick that its first letter ends the
/// sequence that was cut: that's the `~`, which nobody looks for. Without `set +m` the one of a Mac now and then
/// complains in the middle of it.
const PROMPT: &str = r"set +m; printf '\r\n~prompt '; head -c 5 | tr '\033' E";

fn start(name: &str, script: &str) -> Server {
    Server::start_as(name, &sh(script), |server| {
        server.env("EDITOR", EDITOR);
    })
}

fn has(frame: &Frame, wanted: &str, gone: &str) -> bool {
    let text = frame.text();
    text.contains(wanted) && !text.contains(gone)
}

fn signal(process: u32, signal: Signal) {
    kill_process(i32::try_from(process).ok().and_then(Pid::from_raw).unwrap(), signal).unwrap();
}

/// Each of these is there, after the one before it, and nothing is of the picture that a program drew. The shell of a Mac now and then
/// complains of its `set -m` as a program begins, so other words may be between two of them.
fn follow(screen: &str, words: &[&str]) -> bool {
    let next = |from: usize, word: &&str| Some(from + screen.get(from..)?.find(*word)? + word.len());
    words.iter().try_fold(0, next).is_some() && !["editing", "editor"].iter().any(|drawn| screen.contains(drawn))
}

/// What shows when the last words of a program come together with those of the shell, to a server that had no time for
/// them and has to hear a key first. The shell shows that one, and the next four.
/// `after` is what the program does before it ends.
fn after_last_words(name: &str, first: &str, [last, after]: [&str; 2]) -> (Server, Window) {
    let script = r#"stty raw -echo; set -m; printf before
        sh -c 'printf "$FIRST"; dd bs=1 count=1 2>/dev/null >&2
            until [ -e go ]; do sleep 0.01; done; printf "$LAST"; eval "$AFTER"'
        printf ' prompt '; echo > done; head -c 5 | tr "\033" E; read -r line"#; // by itself, as at a prompt
    let server = Server::start_as(name, &sh(script), |server| {
        at_home(server);
        server.env("FIRST", first).env("LAST", last).env("AFTER", after);
    });
    let mut window = server.window();
    window.see("first");
    window.type_in("q");
    thread::sleep(Duration::from_millis(100)); // it has to reach the program
    signal(server.process.id(), Signal::STOP);
    thread::sleep(Duration::from_millis(100)); // it takes a moment to stop
    window.type_in("x"); // which it hears before those words
    fs::write(server.home.join("go"), "").unwrap();
    let end = Instant::now() + PATIENCE;
    while !server.home.join("done").exists() {
        assert!(Instant::now() < end, "the shell never went on");
        thread::sleep(Duration::from_millis(10));
    }
    signal(server.process.id(), Signal::CONT);
    (server, window)
}

#[test]
fn a_shell_has_its_screen_and_its_keys_back() {
    let script = format!("stty raw -echo; set -m; printf before; sh -c \"$EDITOR\"; {PROMPT}; sleep 60");
    let server = start("killed", &script);
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "prompt"]), "the screen of the shell");
    // Neither the click nor what the keys would be for the editor.
    window.point(2, 2, Act::Press(Button::Left));
    window.point(2, 2, Act::Release(Button::Left));
    window.press("Escape", None);
    window.press("ArrowUp", None);
    window.type_in("x");
    window.see("prompt EE[Ax");
    window.until(|frame| frame.cursor.is_some(), "a cursor");
}

/// Each of the two screens has its own keys.
#[test]
fn the_next_program_with_the_whole_screen_has_plain_keys_too() {
    let script = r#"stty raw -echo; set -m; sh -c "$EDITOR"
        printf "\r\n~prompt"; read -r line
        sh -c 'printf "\033[?1049hnext "; head -c 2 | tr "\033" E; sleep 60'; :"#;
    let server = start("killed-next", script);
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("prompt");
    window.type_in("\n");
    window.see("next");
    window.press("Escape", None);
    window.type_in("x");
    window.see("next Ex");
}

/// As an agent that shows what it does below the prompt.
#[test]
fn a_shell_has_its_keys_back_from_a_program_that_left_the_screen_alone() {
    let agent = r#"sh -c 'printf "\033[>1u\r\nasked"; dd bs=1 count=1 2>/dev/null >&2; kill -9 $$'"#;
    let server = Server::start("killed-inline", &sh(&format!("stty raw -echo; set -m\n{agent}\n{PROMPT}; sleep 60")));
    let mut window = server.window();
    window.see("asked");
    window.type_in("q");
    window.see("prompt");
    window.press("Escape", None);
    window.type_in("xxxx");
    window.see("prompt Exxxx");
    window.see("asked");
}

#[test]
fn a_program_that_leaves_by_itself_draws_nothing_on_the_screen_of_the_shell() {
    let (_server, mut window) =
        after_last_words("killed-not", r"\033[?1049hfirst", [r"\033[H\033[2Jlast\033[?1049l", ""]);
    let done = |screen: &str| screen.contains("before") && screen.contains("prompt") && !screen.contains("last");
    window.wait(done, "the prompt after its last words");
}

/// It goes back to a place that it saved.
#[test]
fn a_program_that_ends_by_itself_still_has_the_place_that_it_saved() {
    let first = r"\033[>1u\r\nfirst \0337\r\nmore";
    let (_server, mut window) = after_last_words("killed-saved", first, [r"\033[<u\0338here", ""]);
    window.wait(|screen| follow(screen, &["first here", "more"]), "the prompt after its last words");
}

/// As an ssh whose link was cut, with an editor at the other side: it says so on the screen that the editor had.
#[test]
fn the_last_words_of_a_program_stay_above_the_prompt() {
    let script = r#"stty raw -echo; set -m; printf before
        sh -c 'printf "\033[?1049h\033[2;1Heditor"; dd bs=1 count=1 2>/dev/null >&2
            printf "\r\nthe link was cut\r\n"; exit 255'
        read -r -t 1 line; printf 'prompt'; read -r line"#;
    let server = Server::start("killed-reason", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "\nthe link was cut\nprompt"]), "the reason");
}

/// As when a link is cut while a tmux at its other side draws, and all of it comes together. Something that the program started may
/// be there a moment longer, and then the prompt was on the whole screen before.
#[test]
fn what_a_program_asked_for_as_it_drew_ends_with_it() {
    let last = r"\033[2;5H\033[?1000h\033[?1006h\033[>1u\r\nthe link was cut\r\n";
    for (name, after, wait) in [("killed-asking", "", 0), ("killed-asking-late", "(exec sleep 1) &", 1500)] {
        let (_server, mut window) = after_last_words(name, r"\033[?1049h\033[Hfirst editing", [last, after]);
        window.wait(|screen| screen.contains("prompt"), "the prompt");
        thread::sleep(Duration::from_millis(wait)); // until it's gone too
        window.press("Escape", None);
        window.wait(|screen| follow(screen, &["before", "\nthe link was cut\n", "prompt"]), "the reason");
        window.point(2, 2, Act::Press(Button::Left));
        window.point(2, 2, Act::Release(Button::Left));
        window.type_in("abc");
        window.see("prompt xEabc");
    }
}

/// It goes back to a place that it saved, and where it did that may not show again.
#[test]
fn a_prompt_that_draws_goes_over_no_last_words() {
    let script = r#"stty raw -echo; set -m; printf before
        sh -c 'printf "\033[?1049h\033[Heditor"; dd bs=1 count=1 2>/dev/null >&2
            printf "\r\nthe link was cut\r\n"; exit 255'
        printf '\0337\033[1;30H12:12\0338$ prompt'; read -r line"#;
    let server = Server::start("killed-clock", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "\nthe link was cut\n", "$ prompt"]), "the reason");
}

/// Of a shell that says nothing of where it begins, and draws at its own line.
#[test]
fn a_prompt_that_comes_at_once_takes_no_last_words_away() {
    let script = r#"stty raw -echo; set -m
        for time in 1 2 3 4 5 6 7 8 9 10; do
            printf "\033[H\033[2Jbefore"
            sh -c 'printf "\033[?1049h\033[2;1Heditor $0"; dd bs=1 count=1 2>/dev/null >&2
                printf "\r\nthe link was cut\r\n"; exit 255' "$time."
            printf "~/x\033[K\r\n\033[32mprompt $time.\033[0m\033[J"; read -r line
        done"#;
    let server = Server::start("killed-at-once", &sh(script));
    let mut window = server.window();
    for time in 1..=10 {
        window.see(&format!("editor {time}."));
        window.type_in("q");
        window.wait(
            |screen| follow(screen, &["before", &format!("\nthe link was cut\n~/x\nprompt {time}.")]),
            "the reason",
        );
        window.type_in("\n");
    }
}

#[test]
fn a_last_line_as_wide_as_the_window_stays_whole() {
    let script = r#"stty raw -echo; set -m; printf before
        sh -c 'printf "\033[?1049h\033[Heditor"; dd bs=1 count=1 2>/dev/null >&2; printf "\r\n%37send" cut; exit 255'
        read -r -t 1 line; printf 'prompt'; read -r line"#;
    let server = Server::start("killed-wide", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "cutend\nprompt"]), "all of the line");
}

/// What it started may take a moment longer, and the prompt comes before that.
#[test]
fn the_prompt_stays_when_a_child_of_the_program_ends_after_it() {
    let editor = r#"printf "\033[?1049h\033[>1uediting"; dd bs=1 count=1 2>/dev/null >&2; sleep 1 & kill -9 $$"#;
    let script = format!("stty raw -echo; set -m; printf before; sh -c \"$CHILD\"; {PROMPT}; sleep 60");
    let server = Server::start_as("killed-child", &sh(&script), |server| {
        server.env("CHILD", editor);
    });
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("prompt");
    thread::sleep(Duration::from_millis(1500));
    window.press("Escape", None);
    window.type_in("xxxx");
    window.wait(|screen| follow(screen, &["before", "prompt Exxxx"]), "the same prompt");
}

/// Its last words and those of the shell come in one go, and nothing tells them apart. The kill may cut a sequence in two,
/// and then the first letter of the shell ends it, in any terminal: here that's one that nobody looks for.
#[test]
fn the_prompt_shows_though_the_program_was_printing() {
    let script = r#"stty raw -echo; exec 2>/dev/null; n=0
        while [ $n -lt 10 ]; do
            n=$((n + 1)); printf "\033[H\033[2Jbefore $n."
            (until [ -e go ]; do sleep 0.01; done; kill -9 "$(cat busy)") &
            sh -c 'stty raw -echo; printf "\033[?1049h"; echo $$ > busy; while :; do printf "\033[3;1Hediting"; done'
            rm busy go; printf "\r\nthe prompt $n."; read -r line
        done; sleep 60"#;
    let server = Server::start_as("killed-busy", &["/bin/sh", "-ic", script], at_home);
    let mut window = server.window();
    for time in 1..=10 {
        let [before, prompt] = ["before", "prompt"].map(|word| format!("{word} {time}."));
        // One that's gone before the server looks is nobody it knows of.
        window.wait(|screen| screen.contains("editing") && !screen.contains("before"), "the program");
        fs::write(server.home.join("go"), "").unwrap();
        // A word that was drawn may stay before it.
        window.wait(|screen| screen.starts_with(&before) && screen.contains(&prompt), &prompt);
        window.type_in("\n");
    }
}

/// zsh takes the terminal as the last program left it for what the next ones should have.
#[test]
fn control_c_works_in_what_zsh_runs_after_a_program_that_was_killed() {
    let server = Server::start_as("killed-tty", &[], |server| {
        at_home(server);
        let home = server.get_current_dir().unwrap().to_owned();
        fs::write(home.join(".zshrc"), "PS1='prompt> '\n").unwrap();
        server.env("SHELL", "/bin/zsh").env("HOME", &home).env_remove("ZDOTDIR");
    });
    let mut window = server.window();
    window.see("prompt>");
    window.type_in("sh -c 'stty raw; kill -9 $$'\r");
    window.see("killed");
    window.type_in("echo left $(stty -a | grep -c -e -isig -e -icrnl)\r");
    window.see("left 0");
}

/// It's still there, for whoever wants it back in front.
#[test]
fn a_program_that_only_stopped_keeps_what_it_took() {
    let editor = r#"sh -c 'printf "\033[?1049h\033[>1uediting"; dd bs=1 count=1 2>/dev/null >&2; kill -STOP $$
        stty raw -echo; printf " again "; head -c 5 | tr "\033" E; sleep 60'"#;
    let script = format!(
        "stty raw -echo; printf before\n{editor}\nstty raw -echo; printf ' shell '; head -c 5 | tr '\\033' E; fg; :"
    );
    let server = Server::start("killed-stopped", &["/bin/sh", "-ic", &script]);
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("shell");
    window.press("Escape", None);
    window.until(|frame| has(frame, "E[27u", "before"), "the keys as the program wants them");
    window.see("again");
    window.press("Escape", None);
    // Some shells say the whole command again at `fg`, and what comes after it may go on in the next line.
    let twice = |frame: &Frame| frame.text().replace('\n', "").matches("E[27u").count() == 2;
    window.until(|frame| twice(frame) && !frame.text().contains("before"), "the same after it's back");
}

/// The one before was stopped, with the whole screen still its own, and ends while the next one has it.
#[test]
fn a_program_keeps_what_it_took_when_one_from_before_ends() {
    let script = r#"stty raw -echo; printf before
        sh -c 'printf "\033[?1049h\033[>1uediting"; dd bs=1 count=1 2>/dev/null >&2; kill -STOP $$'
        first=$(jobs -p); (sleep 1; kill -9 $first) &
        stty raw -echo # which the shell undid for the one that stopped
        sh -c 'printf "\033[?1049h\033[>1u\r\nagain "; head -c 5 | tr "\033" E; sleep 60'
        :"#;
    let server = Server::start("killed-earlier", &["/bin/sh", "-ic", script]);
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("again");
    thread::sleep(Duration::from_millis(1500)); // until nothing is left of the first
    window.press("Escape", None);
    window.until(|frame| has(frame, "again E[27u", "before"), "the keys as the second wants them");
}

/// Such as an editor with a shell inside, where something is killed that had its own idea of the keys.
#[test]
fn a_program_keeps_what_it_took_when_one_that_it_started_is_killed() {
    let editor = r#"stty raw -echo; set -m; printf before; sh -c "$EDITOR_TEXT"; :"#;
    let inside = r#"printf "\033[?1049h\033[>1uediting"; sleep 0.3; set -m
        sh -c 'printf "\033[?1049h\r\ninside"; dd bs=1 count=1 2>/dev/null >&2; kill -9 $$'
        printf "\r\nback "; set +m; head -c 5 | tr "\033" E; sleep 60"#;
    let server = Server::start_as("killed-inside", &sh(editor), |server| {
        server.env("EDITOR_TEXT", inside);
    });
    let mut window = server.window();
    window.see("inside");
    window.type_in("q");
    window.see("back");
    window.press("Escape", None);
    window.until(|frame| has(frame, "back E[27u", "before"), "the keys as the editor wants them");
}

/// The keys on the screen of the shell are still those of whoever took them there.
#[test]
fn a_program_keeps_its_keys_when_one_that_it_started_had_the_whole_screen() {
    let outer = r#"stty raw -echo; set -m; sh -c "$AGENT"; :"#;
    let agent = r#"printf "\033[>1uagent"; sleep 0.3; set -m; sh -c "$EDITOR"
        printf "\r\n~back "; set +m; head -c 5 | tr "\033" E; sleep 60"#;
    let server = Server::start_as("killed-agent", &sh(outer), |server| {
        server.env("AGENT", agent).env("EDITOR", EDITOR);
    });
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["agent", "back"]), "the screen of the agent");
    window.press("Escape", None);
    window.see("back E[27u");
}

/// `tput smcup` in a function of the shell: it did what it was for, and reads no keys. What comes after it may.
#[test]
fn a_program_that_only_changes_the_screen_leaves_it_so() {
    let script = r#"printf before; set -m; sh -c 'printf "\033[?1049h"; sleep 0.2'; sleep 0.2; printf 'drawn '
        read -r line; sh -c 'stty raw; printf "over "; sleep 0.2; stty -raw'; sleep 0.2; printf 'still '; read -r line; printf '\033[?1049l'; sleep 60"#;
    let server = Server::start("killed-tput", &sh(script));
    let mut window = server.window();
    window.until(|frame| has(frame, "drawn", "before"), "the whole screen");
    window.type_in("\n");
    window.until(|frame| has(frame, "still", "before"), "the whole screen after another program");
    window.type_in("\n");
    window.until(|frame| has(frame, "before", "drawn"), "the screen of the shell");
}
