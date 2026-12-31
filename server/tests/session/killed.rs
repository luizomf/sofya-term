//! The shell gets the screen and the keys back that a killed program had taken, with only its last words. No other
//! program loses them.

use super::*;

/// Takes the whole screen and all that comes with it. Once it gets a byte, it's killed in the middle of a sequence. The
/// shell shows the command that was killed as it was written, so the scripts here have it in a variable.
const EDITOR: &str = r#"printf "\033[?1049h\033[>1u\033[>4;2m\033[?1;1000;1006;2004h\033[5;8r\033[?25l"
    printf "\033[2;1Hediting"; dd bs=1 count=1 2>/dev/null >&2; printf "\033[38;5"; kill -9 $$"#;
/// A shell at its prompt, which shows the next five bytes. Its first letter may end the sequence that was cut: that's
/// what the `~` is for. Without `set +m` the shell of a Mac may complain in the middle.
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

/// Whether these come in this order, with nothing of the picture that a program drew.
fn follow(screen: &str, words: &[&str]) -> bool {
    let next = |from: usize, word: &&str| Some(from + screen.get(from..)?.find(*word)? + word.len());
    words.iter().try_fold(0, next).is_some() && !["editing", "editor"].iter().any(|drawn| screen.contains(drawn))
}

/// Starts something that lives for a second longer than the program, and says who it is.
const CHILD: &str = "sh -c 'echo $$ > child; exec sleep 1' &";

fn until_the_child_is_gone(server: &Server) {
    let end = Instant::now() + PATIENCE;
    let child = || fs::read_to_string(server.home.join("child")).ok()?.trim().parse().ok().and_then(Pid::from_raw);
    while child().is_none_or(|child| test_kill_process(child).is_ok()) {
        assert!(Instant::now() < end, "it's still there");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A program whose last words come together with those of the shell, while the server is busy and reads a key first.
/// The shell shows that key and the next four. `after` is what the program does before it ends.
fn after_last_words(name: &str, first: &str, [last, after]: [&str; 2]) -> (Server, Window) {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf before
        sh -c 'printf "$FIRST"; dd bs=1 count=1 2>/dev/null >&2; echo > read
            until [ -e go ]; do sleep 0.01; done; printf "$LAST"; eval "$AFTER"'
        printf ' prompt '; echo > done; head -c 5 | tr "\033" E; read -r line"#;
    let server = Server::start_as(name, &sh(script), |server| {
        at_home(server);
        server.env("FIRST", first).env("LAST", last).env("AFTER", after);
    });
    let mut window = server.window();
    window.see("first");
    window.type_in("q");
    let wait_for = |file: &str| {
        let end = Instant::now() + PATIENCE;
        while !server.home.join(file).exists() {
            assert!(Instant::now() < end, "there's no {file}");
            thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for("read");
    signal(server.process.id(), Signal::STOP);
    thread::sleep(Duration::from_millis(100)); // it takes a moment to stop
    window.type_in("x"); // the server reads this before those words
    fs::write(server.home.join("go"), "").unwrap();
    wait_for("done");
    signal(server.process.id(), Signal::CONT);
    (server, window)
}

#[test]
fn a_shell_has_its_screen_and_its_keys_back() {
    let script =
        format!("stty raw -echo; exec 2</dev/tty; set -m; printf before; sh -c \"$EDITOR\"; {PROMPT}; sleep 60");
    let server = start("killed", &script);
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "prompt"]), "the screen of the shell");
    window.point(2, 2, Act::Press(Button::Left));
    window.point(2, 2, Act::Release(Button::Left));
    window.press("Escape", None);
    window.press("ArrowUp", None);
    window.type_in("x");
    window.see("prompt EE[Ax");
    window.until(|frame| frame.cursor.is_some(), "a cursor");
}

#[test]
fn the_next_program_with_the_whole_screen_has_plain_keys_too() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; sh -c "$EDITOR"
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

/// As an agent that draws below the prompt.
#[test]
fn a_shell_has_its_keys_back_from_a_program_that_left_the_screen_alone() {
    let agent = r#"sh -c 'printf "\033[>1u\r\nasked"; dd bs=1 count=1 2>/dev/null >&2; kill -9 $$'"#;
    let server = Server::start(
        "killed-inline",
        &sh(&format!("stty raw -echo; exec 2</dev/tty; set -m\n{agent}\n{PROMPT}; sleep 60")),
    );
    let mut window = server.window();
    window.see("asked");
    window.type_in("q");
    window.see("prompt");
    window.press("Escape", None);
    window.type_in("xxxx");
    window.see("prompt Exxxx");
    window.see("asked");
}

/// Some shells ask for the keys, and then run something before each prompt, such as what marks it.
#[test]
fn a_shell_keeps_the_keys_that_it_asked_for_when_what_it_runs_ends() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf "\033]133;A\007\033[>1uasks"; read -r line
        sh -c 'printf " marks"; dd bs=1 count=1 2>/dev/null >&2'
        printf " prompt "; set +m; head -c 5 | tr "\033" E; sleep 60"#;
    let server = Server::start("killed-none", &sh(script));
    let mut window = server.window();
    window.see("asks");
    window.type_in("\n");
    window.see("marks");
    window.type_in("q");
    window.see("prompt");
    window.press("Escape", None);
    window.see("prompt E[27u");
}

/// They may be of a program that died before the server looked, for which the shell itself stands here. If they are still
/// on when a command begins, or if the shell marks nothing, they go with the next program that ends.
#[test]
fn keys_that_nobody_turned_off_go_with_the_next_program() {
    for (name, prompt, command) in
        [("killed-abandoned", r"\033]133;A\007", r"\033]133;C\007"), ("killed-unmarked", "", "")]
    {
        let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf "$PROMPT\033[>1uasks"; read -r line; printf "$COMMAND"
            sh -c 'printf " next"; dd bs=1 count=1 2>/dev/null >&2'
            printf " prompt "; set +m; head -c 2 | tr "\033" E; sleep 60"#;
        let server = Server::start_as(name, &sh(script), |server| {
            server.env("PROMPT", prompt).env("COMMAND", command);
        });
        let mut window = server.window();
        window.see("asks");
        window.type_in("\n");
        window.see("next");
        window.type_in("q");
        window.see("prompt");
        window.press("Escape", None);
        window.type_in("x");
        window.see("prompt Ex");
    }
}

/// They are read together with a prompt that goes to other places on the screen.
#[test]
fn the_last_words_stay_though_a_prompt_that_draws_comes_at_once() {
    let prompt = r"\0337\033[1;30H12:12\0338$";
    let last = format!(r"\r\nthe link was cut\r\n{prompt}");
    let (_server, mut window) = after_last_words("killed-merged", r"\033[?1049h\033[Hfirst", [&last, ""]);
    window.wait(|screen| follow(screen, &["before", "\nthe link was cut\n", "$ prompt"]), "the reason");
}

/// The rows that end a picture are read the same way, and are no words: the program went on to another place, and
/// didn't come back as a prompt does.
#[test]
fn the_last_rows_of_a_picture_are_no_last_words() {
    let last = r"editing one\r\nediting two\r\n\033[5;1H";
    let (_server, mut window) = after_last_words("killed-rows", r"\033[?1049h\033[Hfirst", [last, ""]);
    window.wait(|screen| follow(screen, &["before", "prompt"]), "the prompt and no picture");
}

#[test]
fn a_program_that_leaves_by_itself_draws_nothing_on_the_screen_of_the_shell() {
    let (_server, mut window) =
        after_last_words("killed-not", r"\033[?1049hfirst", [r"\033[H\033[2Jlast\033[?1049l", ""]);
    let done = |screen: &str| screen.contains("before") && screen.contains("prompt") && !screen.contains("last");
    window.wait(done, "the prompt after its last words");
}

#[test]
fn a_program_that_ends_by_itself_still_has_the_place_that_it_saved() {
    let first = r"\033[>1u\r\nfirst \0337\r\nmore";
    let (_server, mut window) = after_last_words("killed-saved", first, [r"\033[<u\0338here", ""]);
    window.wait(|screen| follow(screen, &["first here", "more"]), "the prompt after its last words");
}

/// As an ssh whose link was cut: it says so on the screen of the editor that ran on the other side.
#[test]
fn the_last_words_of_a_program_stay_above_the_prompt() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf before
        sh -c 'printf "\033[?1049h\033[2;1Heditor"; dd bs=1 count=1 2>/dev/null >&2
            printf "\r\nthe link was cut\r\n"; exit 255'
        read -r -t 1 line; printf 'prompt'; read -r line"#;
    let server = Server::start("killed-reason", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "\nthe link was cut\nprompt"]), "the reason");
}

/// As when a link is cut while a tmux on its other side draws, and all of it is read at once. A child of the program
/// may live a moment longer, and then the prompt comes on the whole screen first.
#[test]
fn what_a_program_asked_for_as_it_drew_ends_with_it() {
    let last = r"\033[2;5H\033[?1000h\033[?1006h\033[>1u\r\nthe link was cut\r\n";
    for (name, after) in [("killed-asking", ""), ("killed-asking-late", CHILD)] {
        let (server, mut window) = after_last_words(name, r"\033[?1049h\033[Hfirst editing", [last, after]);
        window.wait(|screen| screen.contains("prompt"), "the prompt");
        if !after.is_empty() {
            until_the_child_is_gone(&server);
        }
        window.press("Escape", None);
        window.wait(|screen| follow(screen, &["before", "\nthe link was cut\n", "prompt"]), "the reason");
        window.point(2, 2, Act::Press(Button::Left));
        window.point(2, 2, Act::Release(Button::Left));
        window.type_in("abc");
        window.see("prompt xEabc");
    }
}

/// The prompt goes back to a place that it saved, which the last words may be in.
#[test]
fn a_prompt_that_draws_goes_over_no_last_words() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf before
        sh -c 'printf "\033[?1049h\033[Heditor"; dd bs=1 count=1 2>/dev/null >&2
            printf "\r\nthe link was cut\r\n"; exit 255'
        printf '\0337\033[1;30H12:12\0338$ prompt'; read -r line"#;
    let server = Server::start("killed-clock", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "\nthe link was cut\n", "$ prompt"]), "the reason");
}

/// Of a shell that doesn't mark its prompt.
#[test]
fn a_prompt_that_comes_at_once_takes_no_last_words_away() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m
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
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf before
        sh -c 'printf "\033[?1049h\033[Heditor"; dd bs=1 count=1 2>/dev/null >&2; printf "\r\n%37send" cut; exit 255'
        read -r -t 1 line; printf 'prompt'; read -r line"#;
    let server = Server::start("killed-wide", &sh(script));
    let mut window = server.window();
    window.see("editor");
    window.type_in("q");
    window.wait(|screen| follow(screen, &["before", "cutend\nprompt"]), "all of the line");
}

/// A child may live a moment longer than the program, and the prompt comes before its end.
#[test]
fn the_prompt_stays_when_a_child_of_the_program_ends_after_it() {
    let editor = r#"printf "\033[?1049h\033[>1uediting"; dd bs=1 count=1 2>/dev/null >&2; "#;
    let editor = format!("{editor}{CHILD} kill -9 $$");
    let script =
        format!("stty raw -echo; exec 2</dev/tty; set -m; printf before; sh -c \"$CHILD\"; {PROMPT}; sleep 60");
    let server = Server::start_as("killed-child", &sh(&script), |server| {
        at_home(server);
        server.env("CHILD", editor);
    });
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("prompt");
    until_the_child_is_gone(&server);
    window.press("Escape", None);
    window.type_in("xxxx");
    window.wait(|screen| follow(screen, &["before", "prompt Exxxx"]), "the same prompt");
}

/// What the program and the shell printed is read at once, and nothing tells them apart. The kill may cut a sequence in
/// two, which the first letter of the shell then ends: the `~`.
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
        // The server doesn't know a program that ended before it looked.
        window.wait(|screen| screen.contains("editing") && !screen.contains("before"), "the program");
        fs::write(server.home.join("go"), "").unwrap();
        window.wait(|screen| screen.starts_with(&before) && screen.contains(&prompt), &prompt);
        window.type_in("\n");
    }
}

/// zsh gives the next programs the terminal as the last one left it.
#[test]
fn control_c_works_in_what_zsh_runs_after_a_program_that_was_killed() {
    let server = Server::start_as("killed-tty", &[], |server| {
        at_home(server);
        let home = server.get_current_dir().unwrap().to_owned();
        fs::write(home.join(".zshrc"), "PS1='prompt> '\nunset HISTFILE\n").unwrap();
        server.env("SHELL", "/bin/zsh").env_remove("ZDOTDIR");
    });
    let mut window = server.window();
    window.see("prompt>");
    window.type_in("sh -c 'stty raw; kill -9 $$'\r");
    window.see("killed");
    window.type_in("echo left $(stty -a | grep -c -e -isig -e -icrnl)\r");
    window.see("left 0");
}

#[test]
fn a_program_that_only_stopped_keeps_what_it_took() {
    let editor = r#"sh -c 'printf "\033[?1049h\033[>1uediting"; dd bs=1 count=1 2>/dev/null >&2; kill -STOP $$
        stty raw -echo; printf " again "; head -c 5 | tr "\033" E; sleep 60'"#;
    let script = format!(
        "stty raw -echo; exec 2</dev/tty; printf before\n{editor}\nstty raw -echo; printf ' shell '; head -c 5 | tr '\\033' E; fg; :"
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
    // Some shells repeat the command at `fg`, and what follows may wrap.
    let twice = |frame: &Frame| frame.text().replace('\n', "").matches("E[27u").count() == 2;
    window.until(|frame| twice(frame) && !frame.text().contains("before"), "the same after it's back");
}

/// The earlier one was stopped with the whole screen, and ends while the next one has it.
#[test]
fn a_program_keeps_what_it_took_when_one_from_before_ends() {
    let script = r#"stty raw -echo; exec 2</dev/tty; printf before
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

/// As an editor with a shell inside, where a program is killed that had set the keys its own way.
#[test]
fn a_program_keeps_what_it_took_when_one_that_it_started_is_killed() {
    let editor = r#"stty raw -echo; exec 2</dev/tty; set -m; printf before; sh -c "$EDITOR_TEXT"; :"#;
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

#[test]
fn a_program_keeps_its_keys_when_one_that_it_started_had_the_whole_screen() {
    let outer = r#"stty raw -echo; exec 2</dev/tty; set -m; sh -c "$AGENT"; :"#;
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

/// A shell function may call `tput smcup`, which ends at once and reads no keys. What comes after it may.
#[test]
fn a_program_that_only_changes_the_screen_leaves_it_so() {
    let script = r#"printf before; exec 2</dev/tty; set -m; sh -c 'printf "\033[?1049h"; sleep 0.2'; sleep 0.2; printf 'drawn '
        read -r line; sh -c 'stty raw; printf "over "; sleep 0.2; stty -raw'; sleep 0.2; printf 'still '; read -r line; printf '\033[?1049l'; sleep 60"#;
    let server = Server::start("killed-tput", &sh(script));
    let mut window = server.window();
    window.until(|frame| has(frame, "drawn", "before"), "the whole screen");
    window.type_in("\n");
    window.until(|frame| has(frame, "still", "before"), "the whole screen after another program");
    window.type_in("\n");
    window.until(|frame| has(frame, "before", "drawn"), "the screen of the shell");
}
