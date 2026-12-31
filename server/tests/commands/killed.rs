//! What a shell that marks its commands has after a program with the whole screen was killed: all that was there before it, its
//! prompt with the marks around it, and between the two only why the program ended.

use super::*;

/// What a tmux at the other side of an ssh shows: a shell, whose words go on from wherever the cursor is, and a line below it.
const FAR: &str = r"stty raw -echo
printf '\033[?1049h\033[?1h\033=\033[H\033[2J\033[30;1H\033[30m\033[42mpicture\033(B\033[m\033[?25h\033[1;1H'
printf 'far$ picture\r\n'
";
/// As an ssh, once the other side is gone.
const REASON: &str = "Connection to host closed by remote host.\nConnection to host closed.";
/// Waits until somebody wants it to end, for longer than it takes to know that the last thing it said wasn't the end.
const WAIT: &str = "echo > ready; while [ ! -e go ]; do sleep 0.02; done; rm go ready\n";
const SAY: &str =
    r"printf 'Connection to host closed by remote host.\r\n'; printf 'Connection to host closed.\r\n'; exit 255";

/// A zsh where forty lines were printed, and a program with the whole screen that was there for a while.
struct Case {
    home: Home,
    pane: u32,
    talk: Talk,
}

impl Case {
    fn new(name: &str, program: &str) -> Self {
        let home = Home::new(name);
        fs::write(home.folder.join("far"), format!("{FAR}{program}")).unwrap();
        fs::write(home.folder.join("lines"), "i=0; while [ $i -lt 40 ]; do i=$((i + 1)); echo line $i; done\n")
            .unwrap();
        let pane = home.open(&[]);
        let mut talk = home.talk(pane);
        home.wait_to_see(pane, "%");
        talk.give("sh lines");
        talk.see_prompt();
        Self { home, pane, talk }
    }

    fn all(&mut self) -> String {
        self.talk.capture(Part::Rows([None, None])).trim_end().into()
    }

    /// Runs this line until its program waits.
    fn begin(&mut self, line: &str) {
        assert!(matches!(self.talk.write(line_of(line)), Reply::Typed(_)), "{line}");
        self.wait_for("ready", true);
        self.home.wait_to_see(self.pane, "picture");
    }

    fn wait_for(&self, file: &str, is_there: bool) {
        let end = Instant::now() + PATIENCE;
        while self.home.folder.join(file).exists() != is_there {
            assert!(Instant::now() < end, "{file}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn go(&self) {
        fs::write(self.home.folder.join("go"), "").unwrap();
    }

    /// Everything above the command is as it was, and so is what's below it, up to the prompt.
    fn see_after(&mut self, before: &str, line: &str, said: &str) {
        let said = if said.is_empty() { String::new() } else { format!("{said}\n") };
        let wanted = format!("{before} {line}\n{said}%");
        let end = Instant::now() + PATIENCE;
        loop {
            let all = self.all();
            if all == wanted {
                return;
            }
            assert!(Instant::now() < end, "it's\n{all}\nand not\n{wanted}");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// How long until what a program said isn't the end of it.
fn outlive() {
    thread::sleep(Duration::from_millis(1500));
}

#[test]
fn a_killed_program_leaves_the_screen_as_it_was() {
    let mut case = Case::new("gone-killed", &format!("echo $$ > number; {WAIT}"));
    let before = case.all();
    case.begin("sh far");
    outlive();
    kill(&case.home);
    // zsh says so too.
    case.see_after(&before, "sh far", "zsh: killed     sh far");
}

/// A shell with no marks where a program with the whole screen was killed, and the lines of the shell after that. The server looks
/// all the time whether the program is still there, as it does for whoever types or has a window open.
fn after_a_kill(name: &str, lines: &str, wanted: &str) -> (Home, u32) {
    let home = Home::new(name);
    fs::write(home.folder.join("far"), format!("{FAR}echo $$ > number; exec sleep 100\n")).unwrap();
    fs::write(home.folder.join("shell"), format!("set -m\nsh far\n{lines}\nsleep 100\n")).unwrap();
    let pane = home.open(&["/bin/sh", "shell"]);
    home.wait_to_see(pane, "picture");
    outlive();
    kill(&home);
    see_all(&home, pane, wanted);
    (home, pane)
}

/// Whoever wrote its number down there.
fn kill(home: &Home) {
    let number = fs::read_to_string(home.folder.join("number")).unwrap();
    let number = rustix::process::Pid::from_raw(number.trim().parse().unwrap()).unwrap();
    rustix::process::kill_process(number, rustix::process::Signal::KILL).unwrap();
}

/// But for what the shell itself says of its programs, which each shell does in its own way.
fn see_all(home: &Home, pane: u32, wanted: &str) {
    let end = Instant::now() + PATIENCE;
    loop {
        let all = home.talk(pane).capture(Part::Rows([None, None]));
        let lines = all.trim_end().lines().filter(|line| !line.starts_with("shell: ") && *line != "Killed");
        if lines.collect::<Vec<_>>().join("\n") == wanted {
            return;
        }
        assert!(Instant::now() < end, "it's\n{all}\nand not\n{wanted}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn what_a_shell_says_after_a_kill_goes_to_the_left_whenever_it_comes() {
    after_a_kill("kill-one", r"printf 'said\nnext'", "said\nnext");
    after_a_kill("kill-two", r"printf 'said'; sleep 0.3; printf '\nnext'", "said\nnext");
    after_a_kill("kill-late", r"sleep 0.3; printf 'said\nnext'", "said\nnext");
}

/// Some draw with that.
#[test]
fn a_program_after_a_kill_goes_right_below_if_it_asks_for_that() {
    let lines = r"stty sane; echo even; while [ ! -e go ]; do sleep 0.02; done; stty raw; printf 'down\nstairs'";
    let (home, pane) = after_a_kill("kill-then", lines, "even");
    fs::write(home.folder.join("go"), "").unwrap();
    see_all(&home, pane, "even\ndown\n    stairs");
}

#[test]
fn the_reason_of_an_ssh_is_all_that_stays_of_it() {
    let mut case = Case::new("gone-reason", &format!("{WAIT}{SAY}"));
    let before = case.all();
    case.begin("sh far");
    outlive();
    case.go();
    case.see_after(&before, "sh far", REASON);
    assert_eq!(case.talk.capture(Part::Output).trim_end(), REASON);
    // And the same once more, now that there's one above.
    let before = case.all();
    case.begin("sh far");
    outlive();
    case.go();
    case.see_after(&before, "sh far", REASON);
}

/// With the prompt already on the whole screen, since something of the program was still there. The width changes before any
/// Enter, and zsh draws its prompt again: the terminal takes the old one away by its marks.
#[test]
fn a_prompt_that_came_too_soon_keeps_its_marks() {
    let helper = "(exec sleep 1) & ";
    let mut case = Case::new("gone-marks", &format!("{WAIT}{helper}{SAY}"));
    let before = case.all();
    let mut window = case.home.talk(case.pane);
    window.attach(SIZE);
    case.begin("sh far");
    outlive();
    case.go();
    case.see_after(&before, "sh far", REASON);
    assert_eq!(case.talk.capture(Part::Output).trim_end(), REASON);
    for cols in [SIZE.cols - 20, SIZE.cols + 20, SIZE.cols] {
        window.ask(&Request::Resize(Size { cols, ..SIZE }));
        thread::sleep(Duration::from_millis(500));
    }
    case.see_after(&before, "sh far", REASON);
}

/// The commands that somebody ran there too, before the last of the program was gone.
#[test]
fn what_was_done_at_a_prompt_that_came_too_soon_stays() {
    let mut case = Case::new("gone-soon", &format!("{WAIT}(exec sleep 3) & {SAY}"));
    let before = case.all();
    case.begin("sh far");
    outlive();
    case.go();
    case.wait_for("ready", false);
    case.home.wait_to_see(case.pane, "\n%");
    case.talk.give("echo one");
    case.talk.give("echo two");
    case.see_after(&before, "sh far", &format!("{REASON}\n% echo one\none\n% echo two\ntwo"));
    assert_eq!(case.talk.capture(Part::Output).trim_end(), "two");
}

/// It's over with the program, and not with the next one of the same line.
#[test]
fn the_next_program_of_a_line_takes_no_screen_that_it_did_not_ask_for() {
    let mut case = Case::new("gone-next", &format!("{WAIT}{SAY}"));
    let before = case.all();
    let line = "sh far; sleep 2";
    case.begin(line);
    outlive();
    case.go();
    let end = Instant::now() + Duration::from_millis(1500);
    while !case.all().ends_with(REASON) {
        assert!(Instant::now() < end, "while it sleeps:\n{}", case.all());
        thread::sleep(Duration::from_millis(10));
    }
    case.see_after(&before, line, REASON);
}

/// The tab of an ssh has no shell to go back to.
#[test]
fn a_window_for_one_command_says_why_that_ended() {
    let home = Home::new("gone-alone");
    fs::write(home.folder.join("far"), format!("{FAR}{WAIT}{SAY}")).unwrap();
    let pane = home.open(&["/bin/sh", "far"]);
    home.wait_to_see(pane, "picture");
    outlive();
    fs::write(home.folder.join("go"), "").unwrap();
    home.wait_to_see(pane, "sh ended with status 255.");
    let all = home.talk(pane).capture(Part::Rows([None, None]));
    assert!(all.starts_with(&format!("{REASON}\n\nsh ended")), "{all}");
}
