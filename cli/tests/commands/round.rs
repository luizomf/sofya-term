//! Two that wait for each other would do so for good, and neither would say a word.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

/// Works until the file `NAME-over` is there, and runs a command of Sofya meanwhile. With a third word it leaves that in
/// the background, and is that at once. As an agent does, it takes each key when it comes, also while it works.
const BUSY: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
stty -icanon min 1 time 0
say 'state=idle:app=agent'
read -r line; say 'state=working'; cat < /dev/tty > /dev/null &
if [ "$3" ]; then "$SOFYA" $2 & say "state=$3"; fi
[ "$3" ] || { "$SOFYA" $2; echo "$?" > "$1-waited"; }
while [ ! -e "$1-over" ]; do sleep 0.05; done; say 'state=done'; sleep 60
"#;

impl Home {
    /// Opens a window with such an agent.
    fn agent(&self, name: &str, does: &str, then: &str) -> u32 {
        fs::write(self.folder.join("busy"), BUSY).unwrap();
        let sofya = env!("CARGO_BIN_EXE_sofya-cli");
        let line = format!("SOFYA={sofya} sh busy {name} '{does}' {then}");
        let said = self.run(&["new", "-dP", "-F", "#{pane_id}", "-s", name, &line]).unwrap();
        self.until("an agent", || self.run(&["display", "-p", "-t", &said, "#{pane_status}"]) == Ok("idle".into()));
        said.trim_start_matches('%').parse().unwrap()
    }

    fn start(&self, pane: u32) {
        self.run(&["type", "-t", &format!("%{pane}"), "--enter", "--no-wait", "go"]).unwrap();
    }

    fn until_it_waits(&self, from: u32, to: u32) -> String {
        let begins = format!("waits-{from}-{to}-");
        let mut found = String::new();
        self.until("a wait", || {
            let names = fs::read_dir(self.folder.join("between")).into_iter().flatten().flatten();
            let name =
                names.filter_map(|file| file.file_name().into_string().ok()).find(|name| name.starts_with(&begins));
            found = name.unwrap_or_default();
            !found.is_empty()
        });
        found
    }
}

#[test]
fn whoever_closes_a_round_is_told_at_once_and_what_it_said_arrives() {
    let home = Home::new("round");
    // %2 waits for %3, and that for %1, which now writes to %2.
    let first = home.agent("one", "display -p x", "");
    let second = home.agent("two", "wait-window -t %3", "");
    let third = home.agent("three", "wait-window -t %1", "");
    assert_eq!([first, second, third], [1, 2, 3]);
    home.start(first);
    home.start(third);
    home.until_it_waits(third, first);
    home.start(second);
    home.until_it_waits(second, third);
    let began = Instant::now();
    let to = format!("%{second}");
    let (code, why) =
        home.run_in(Some(first), &["type", "-t", &to, "--enter", "--timeout", "30", "hear this"]).unwrap_err();
    assert!(code == 1 && why.starts_with("sofya: that was typed, so don't type it again. "), "{code}: {why}");
    assert!(why.contains("--no-wait"), "with what to do: {why}");
    let (code, why) = home.run_in(Some(first), &["wait-window", "-t", &to, "--timeout", "30"]).unwrap_err();
    assert!(code == 1 && why.starts_with("sofya: This didn't wait: "), "{code}: {why}");
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
    assert_eq!(home.run(&["capture-pane", "-p", "-t", &to]).unwrap().matches("hear this").count(), 1);
    // A text comes without the end of a turn, and so does nothing at all.
    let text = home.run_in(Some(first), &["wait-window", "-t", &to, "--text", "never", "--timeout", "0.3"]);
    assert_eq!(text.unwrap_err().0, 124);
    assert_eq!(home.run_in(Some(first), &["type", "-t", &to, "--enter", "--no-wait", "and this"]), Ok(String::new()));
    // Once the first one ends its turn, the others go on.
    for name in ["one", "three", "two"] {
        fs::write(home.folder.join(format!("{name}-over")), "").unwrap();
    }
    home.until("the end of both waits", || home.file("two-waited") == "0\n" && home.file("three-waited") == "0\n");
}

/// The command that waits there would read it, and the shell after that.
#[test]
fn a_shell_that_waits_for_this_one_gets_no_text_either() {
    let home = Home::new("round-shell");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    for _ in 0..2 {
        home.with_zsh(&["new", "-dP", "sleep 60"]);
    }
    home.with_zsh(&["new", "-d"]);
    let wait = format!("SOFYA_PANE=%3 {} wait-window -t %1", env!("CARGO_BIN_EXE_sofya-cli"));
    home.with_zsh(&["type", "-t", "%3", "--enter", "--no-wait", &wait]);
    home.until_it_waits(3, 1);
    let mut write = home.command(Some(1), &["type", "-t", "%3", "--enter", "--timeout", "20", "touch ran"]);
    let said = String::from_utf8(finish(&mut write).stderr).unwrap();
    assert!(said.starts_with("sofya: nothing was typed: "), "{said}");
    // One at its prompt left its wait in the background, which keeps nobody.
    home.with_zsh(&["new", "-dP"]);
    home.with_zsh(&["type", "-t", "%4", "--enter", "--shell", &format!("{} &", wait.replace("%3", "%4"))]);
    home.until_it_waits(4, 1);
    let mut write = home.command(Some(1), &["type", "-t", "%4", "--enter", "--timeout", "20", "echo hi"]);
    assert_eq!(finish(write.env("SHELL", "/bin/zsh")).stdout, b"ended 0\n");
}

/// Many times over: one of them always hears of it.
#[test]
fn two_that_begin_at_once_never_both_wait() {
    let home = Home::new("round-both");
    let [a, b] = ["a", "b"].map(|name| home.agent(name, "display -p x", ""));
    home.start(a);
    home.start(b);
    for _ in 0..15 {
        let wait = |from: u32, to: u32| {
            let to = format!("%{to}");
            let mut wait = home.command(Some(from), &["wait-window", "-t", &to, "--timeout", "0.8"]);
            sofya_kernel::start(wait.stdout(Stdio::null()).stderr(Stdio::null())).unwrap()
        };
        let mut codes = [wait(a, b), wait(b, a)].map(|mut one| one.wait().unwrap().code().unwrap());
        codes.sort_unstable();
        assert_eq!(codes, [1, 124], "one is told, and the other goes on until its time is over");
    }
}

#[test]
fn a_wait_that_keeps_nobody_from_being_done_is_no_round() {
    let home = Home::new("round-free");
    let first = home.agent("one", "display -p x", "");
    let second = home.agent("two", &format!("wait-window -t %{first}"), "");
    home.start(first);
    home.start(second);
    let file = home.until_it_waits(second, first);
    let wait = ["wait-window", "-t", &format!("%{second}"), "--timeout", "0.5"];
    assert_eq!(home.run_in(Some(first), &wait).unwrap_err().0, 1);
    // It asks something, and whoever waits for it hears that. Another agent may be the one to answer.
    let asks = home.agent("asks", &format!("wait-window -t %{first}"), "blocked:kind=question");
    home.start(asks);
    home.until_it_waits(asks, first);
    home.until("a question", || {
        home.run(&["display", "-p", "-t", &format!("%{asks}"), "#{pane_status}"]) == Ok("blocked question".into())
    });
    let (code, _) = home.run_in(Some(first), &["wait-window", "-t", &format!("%{asks}")]).unwrap_err();
    assert_eq!((code, home.file("asks-waited")), (1, String::new()));
    // A window that hangs doesn't say whether it's busy, and the time is up all the same.
    let server = Pid::from_raw(home.list.process(asks).unwrap().unwrap().try_into().unwrap()).unwrap();
    kill_process(server, Signal::STOP).unwrap();
    let began = Instant::now();
    let waited = home.run_in(Some(first), &["wait-window", "-t", &format!("%{asks}"), "--timeout", "1"]);
    let took = began.elapsed();
    kill_process(server, Signal::CONT).unwrap(); // even if a check fails
    assert_eq!(waited.unwrap_err().0, 124);
    assert!(took < Duration::from_secs(4), "{took:?}");
    // One that was killed waits for nothing any more.
    let process = Pid::from_raw(file.rsplit('-').next().unwrap().parse().unwrap()).unwrap();
    kill_process(process, Signal::KILL).unwrap();
    home.until("the end of it", || home.file("two-waited") == "137\n");
    assert_eq!(home.run_in(Some(first), &wait).unwrap_err().0, 124);
    // It has answered, and what it left in the background still waits.
    let third = home.agent("three", &format!("wait-window -t %{first}"), "done");
    home.start(third);
    home.until_it_waits(third, first);
    let third = format!("%{third}");
    home.until("an answer", || home.run(&["display", "-p", "-t", &third, "#{pane_status}"]) == Ok("done".into()));
    assert_eq!(home.run_in(Some(first), &["wait-window", "-t", &third]), Ok("done".into()));
}
