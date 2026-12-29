//! Every way that two or three machines may be around a tab, by a real ssh to a container and back, each by `sofya` typed at the end
//! of an ssh and by `--host`, and the link cut in the middle. Two users of the container are two machines, `bash` and `zsh`.
//! `just test-far` prepares all that.

use std::{
    io::{Read as _, Write as _},
    net::{Shutdown, TcpListener, TcpStream},
    os::unix::fs::PermissionsExt as _,
    sync::{Arc, Mutex},
};

use super::{
    far::{far, install, until},
    *,
};

/// The way to the container, which a test cuts.
#[derive(Clone, Default)]
struct Way(Arc<Mutex<Cable>>);

#[derive(Default)]
struct Cable {
    cut: Option<Cut>,
    ends: Vec<TcpStream>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Each side hears of it, and nobody gets in.
    Closed,
    /// Nobody hears a word, as when a laptop goes to another network.
    Silent,
}

impl Way {
    /// From a port of its own to that one.
    fn new(to: u16) -> (Self, u16) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let way = Self::default();
        let mine = way.clone();
        thread::spawn(move || {
            for near in listener.incoming().map(Result::unwrap) {
                let there = TcpStream::connect(("127.0.0.1", to)).unwrap();
                let mut cable = mine.0.lock().unwrap();
                if cable.cut == Some(Cut::Closed) {
                    continue;
                }
                cable.ends.extend([near.try_clone().unwrap(), there.try_clone().unwrap()]);
                drop(cable);
                for (from, to) in [(near.try_clone().unwrap(), there.try_clone().unwrap()), (there, near)] {
                    let way = mine.clone();
                    thread::spawn(move || way.carry(from, to));
                }
            }
        });
        (way, port)
    }

    fn carry(&self, mut from: TcpStream, mut to: TcpStream) {
        let mut bytes = vec![0; 65536];
        let mut is_lost = false;
        while let Ok(read @ 1..) = from.read(&mut bytes) {
            // What was lost once never comes: the connection is over, though nobody knows.
            is_lost |= self.0.lock().unwrap().cut == Some(Cut::Silent);
            if !is_lost && to.write_all(&bytes[..read]).is_err() {
                break;
            }
        }
        if !is_lost {
            let _ = to.shutdown(Shutdown::Both);
        }
    }

    fn cut(&self, how: Cut) {
        let mut cable = self.0.lock().unwrap();
        cable.cut = Some(how);
        if how == Cut::Closed {
            cable.ends.drain(..).for_each(|end| drop(end.shutdown(Shutdown::Both)));
        }
    }

    fn mend(&self) {
        self.0.lock().unwrap().cut = None;
    }
}

fn real() -> PathBuf {
    env::var_os("SOFYA_TEST_SSH").expect("just test-far says where the ssh is").into()
}

/// What a line prints on that machine, by an ssh that nobody cuts.
fn on(host: &str, line: &str) -> String {
    let done = Command::new(real().join("ssh")).args([host, line]).stdin(Stdio::null()).output().unwrap();
    String::from_utf8(done.stdout).unwrap().trim_end().to_owned()
}

/// The sessions there, each with how many windows it has in a list, and how many there are in all.
fn there(host: &str) -> (Vec<String>, usize) {
    let listed = on(host, "sofya ls -F '#S'");
    let all = on(host, "ls ~/.local/state/sofya/panes | grep -c 'json$'");
    (listed.lines().map(ToOwned::to_owned).collect(), all.parse().unwrap_or(0))
}

/// Leaves nothing there of the test before, which may have failed in the middle.
fn clear(host: &str) {
    on(host, "pkill sofya");
    until("nothing runs there", || running(host, "[s]ofya") == 0, || on(host, "ps -o user,args"));
    on(host, "rm -rf .local/state/sofya heard place");
}

/// How many programs of that user have this in their line.
fn running(host: &str, what: &str) -> usize {
    on(host, &format!("ps -o user,args | grep -c '^{host} .*{what}'")).parse().unwrap()
}

/// A shell of a login on a Mac looks in the folders of the system first.
fn prepare(folder: &Path) {
    install(&folder.join("home"));
    let line = format!("PATH={}:$PATH\n", folder.join("far/bin").display());
    fs::write(folder.join("home/.profile"), line).unwrap();
}

fn open(name: &str) -> (App, Way) {
    for host in ["bash", "zsh"] {
        clear(host);
    }
    let config = Command::new(real().join("ssh")).args(["-G", "bash"]).output().unwrap().stdout;
    let config = String::from_utf8(config).unwrap();
    let port = config.lines().find_map(|line| line.strip_prefix("port ")?.parse().ok()).unwrap();
    let (way, near) = Way::new(port);
    let app = App::open_with(name, |folder| {
        let bin = folder.join("far/bin");
        fs::create_dir_all(&bin).unwrap();
        let ssh = bin.join("ssh");
        // The way back isn't cut.
        let line = format!(
            "#!/bin/sh\ncase \" $* \" in *' here '*) ;; *) set -- -o Port={near} \"$@\";; esac\nexec {}/ssh \"$@\"\n",
            real().display()
        );
        fs::write(&ssh, line).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
        prepare(folder);
        fs::write(real().join("here"), format!("here={}\n", folder.display())).unwrap();
    });
    let (mut app, here) = (app, 1);
    app.until_panes("it opens", &[here]);
    app.until_the_shell_answers();
    (app, way)
}

impl App {
    /// Types until that machine hears it, as its user would who sees nothing. Returns what a shell there says of a line.
    fn heard(&mut self, host: &str, line: &str) -> String {
        let end = Instant::now() + 3 * PATIENCE;
        loop {
            self.say(&format!("text echo \"[$({line})]\" > ~/heard"));
            for _ in 0..10 {
                let said = if host == "here" {
                    fs::read_to_string(self.folder.join("home/heard")).unwrap_or_default().trim_end().into()
                } else {
                    on(host, "cat heard 2>/dev/null; rm -f heard")
                };
                if let Some(said) = said.strip_prefix('[').and_then(|said| said.strip_suffix(']')) {
                    let _ = fs::remove_file(self.folder.join("home/heard"));
                    return said.into();
                }
                assert!(Instant::now() < end, "{host} hears nothing from {:?}:\n{}", self.tabs(), self.shows());
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// Goes to a machine from the shell in front.
    fn go(&mut self, by_hand: bool, host: &str, who: &str) {
        if by_hand {
            self.say(&format!("text ssh {host}"));
            let pane = self.heard(who, "echo $SOFYA_PANE");
            assert_eq!(
                pane,
                "",
                "no window of Sofya yet:
{}",
                self.shows()
            );
            self.say("text sofya");
        } else {
            self.say(&format!("text {SOFYA} --host {host}"));
        }
    }

    /// What the windows of here have, for whoever reads why a test failed.
    fn shows(&self) -> String {
        let shot = |pane: &u32| {
            let mut line = Command::new(SOFYA);
            line.args(["capture-pane", "-p", "-t", &format!("%{pane}")]).env("SOFYA_STATE_DIR", &self.folder);
            let said = line.stdin(Stdio::null()).output().unwrap();
            let said = [said.stdout, said.stderr].map(|said| String::from_utf8_lossy(&said).trim_end().to_owned());
            format!("--- %{pane}\n{}", said.concat())
        };
        let near = self.list().iter().map(shot).collect::<Vec<_>>().join("\n");
        let far = ["bash", "zsh"].map(|host| {
            let line = "for one in $(sofya lsw -aF '#{pane_id}'); do echo --- $one; sofya capture-pane -pt $one; done";
            format!("=== {host}\n{}", on(host, line))
        });
        format!("{near}\n{}", far.join("\n"))
    }

    fn back(&mut self) {
        self.press("11 b", "control");
        self.press("2 d", "");
    }

    fn names(&self) -> Vec<String> {
        self.tabs().iter().map(|tab| tab.replace('\u{1f}', "@")).collect()
    }

    fn until_names(&self, what: &str, wanted: &[&str]) {
        until(what, || self.names() == wanted, || format!("{:?}", self.names()));
    }
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn from_here_to_another_and_what_runs_there_outlives_the_link() {
    for by_hand in [true, false] {
        let (mut app, way) = open("m-cs");
        let here = app.names();
        let began = Instant::now();
        app.go(by_hand, "bash", "bash");
        let tabs = if by_hand { vec!["home@1"] } else { vec![here[0].as_str(), "home@1"] };
        app.until_names("a tab there", &tabs);
        let pane = app.heard("bash", "echo $SOFYA_PANE $$");
        println!("by hand {by_hand}: a shell there after {:.0?}", began.elapsed());
        assert!(pane.starts_with("%1 "), "{pane}");
        assert_eq!(there("bash"), (vec!["home".into()], 1));

        for (what, cut, lasts) in [("closed", Cut::Closed, 3), ("silent", Cut::Silent, 25)] {
            way.cut(cut);
            thread::sleep(Duration::from_secs(lasts));
            assert_eq!(app.names(), tabs, "the tab waits");
            way.mend();
            let mended = Instant::now();
            assert_eq!(app.heard("bash", "echo $SOFYA_PANE $$"), pane, "the same shell");
            println!("by hand {by_hand}: back {:.1?} after a link that was {what} is there again", mended.elapsed());
            assert_eq!(there("bash"), (vec!["home".into()], 1));
        }
        if by_hand {
            until("its ssh is over, and its window with it", || app.list().is_empty(), || format!("{:?}", app.list()));
        }
        app.back();
        until("here again", || app.panes().iter().all(|pane| *pane < far(1, 0)), || format!("{:?}", app.panes()));
        app.quit();
        assert_eq!(running("bash", "[s]ofya-server"), 1, "it goes on there");
        until("no ssh is left there", || running("bash", "[s]ofya relay") == 0, || on("bash", "ps -o user,args"));
    }
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn from_here_to_here_and_from_there_to_there_goes_around_nothing() {
    let (mut app, _way) = open("m-cc");
    app.say(&format!("text {SOFYA} new -s garden"));
    app.until_names("a session", &["garden"]);
    app.open_tab();
    until("a tab beside it", || app.panes() == [2, 3], || format!("{:?}", app.panes()));
    app.until_the_shell_answers();
    app.go(false, "here", "here");
    app.until_the_shell_answers();
    assert_eq!((app.panes(), app.list()), (vec![2, 3], vec![1, 2, 3]));
    app.go(true, "here", "here");
    assert_eq!(app.heard("here", "echo $SOFYA_PANE"), "%2", "in the tab that has it");
    assert_eq!((app.panes(), app.list()), (vec![2, 3], vec![1, 2, 3]));

    app.go(false, "bash", "bash");
    until("a tab there", || app.panes().contains(&far(1, 1)), || format!("{:?}", app.panes()));
    app.heard("bash", "true");
    app.say("text sofya new -s one");
    until("a session", || app.panes().contains(&far(1, 2)), || format!("{:?}", app.panes()));
    app.heard("bash", "true");
    let tabs = app.panes().len();
    app.go(true, "bash-too", "bash");
    until("the other one", || app.panes().contains(&far(1, 1)), || format!("{:?}", app.panes()));
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), "%1");
    assert_eq!((app.panes().len(), there("bash")), (tabs, (vec!["home".into(), "one".into()], 2)));
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn from_there_back_to_here_is_a_tab_of_here() {
    let (mut app, _way) = open("m-sc");
    app.go(true, "bash", "bash");
    app.until_names("there", &["home@1"]);
    app.heard("bash", "true");
    app.go(true, "here", "here");
    until("here", || app.panes().iter().all(|pane| *pane < far(1, 0)), || format!("{:?}", app.panes()));
    let pane = app.heard("here", "echo $SOFYA_PANE");
    assert_eq!(app.panes(), [pane[1..].parse::<u64>().unwrap()], "one tab, and it's what it shows");
    until("nothing of the way around is left", || there("bash") == (vec![], 0), || format!("{:?}", there("bash")));

    app.go(false, "bash", "bash");
    until("a tab there", || app.panes().len() == 2, || format!("{:?}", app.panes()));
    app.heard("bash", "true");
    app.say("text sofya --host here > ~/place 2>&1; echo over >> ~/place");
    until("a clear word", || on("bash", "cat place").ends_with("over"), || on("bash", "cat place"));
    println!("--host in a tab of there: {}", on("bash", "head -1 place"));
    assert_eq!(app.panes().len(), 2);
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_third_machine_directly_and_through_the_second() {
    let (mut app, way) = open("m-st");
    app.go(true, "bash", "bash");
    app.until_names("the second", &["home@1"]);
    app.heard("bash", "true");
    app.go(true, "zsh", "zsh");
    app.until_names("the third", &["home@2"]);
    let shell = app.heard("zsh", "echo $SOFYA_PANE $$");
    way.cut(Cut::Closed);
    thread::sleep(Duration::from_secs(2));
    way.mend();
    assert_eq!(app.heard("zsh", "echo $SOFYA_PANE $$"), shell, "by the same way, through the second");
    app.back();
    app.until_names("one step back", &["home@1"]);
    until("its ssh went on there", || app.heard("zsh", "echo $SOFYA_PANE").is_empty(), String::new);
    app.quit();

    let (mut app, _way) = open("m-ct");
    let here = app.names()[0].clone();
    for (host, tabs) in [("bash", vec![&*here, "home@1"]), ("zsh", vec![&*here, "home@2", "home@1"])] {
        app.press("18 1", "command");
        app.until_the_shell_answers();
        app.go(false, host, host);
        app.until_names("directly", &tabs);
        app.heard(host, "true");
    }
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_session_open_in_two_places_is_of_whoever_went_there_last() {
    let (mut one, _way) = open("m-two");
    one.go(false, "bash", "bash");
    until("there", || one.panes().len() == 2, || format!("{:?}", one.panes()));
    let shell = one.heard("bash", "echo $$");
    let folder = one.folder.clone();
    let mut other = App::open_with("m-too", |mine| {
        fs::create_dir_all(mine.join("far/bin")).unwrap();
        fs::copy(folder.join("far/bin/ssh"), mine.join("far/bin/ssh")).unwrap();
        prepare(mine);
    });
    other.until_panes("another app", &[1]);
    other.until_the_shell_answers();
    other.go(true, "bash", "bash");
    until("there too", || other.panes() == [far(1, 1)], || format!("{:?}", other.panes()));
    assert_eq!(other.heard("bash", "echo $$"), shell, "the same shell in both");
    assert_eq!(there("bash"), (vec!["home".into()], 1));
    one.enter();
    assert_eq!(one.heard("bash", "echo $$"), shell, "and back in the first, with a key");
    other.enter();
    assert_eq!(other.heard("bash", "echo $$"), shell);
}

/// An sshd takes ten at once by a connection, unless it was told otherwise.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn more_windows_than_a_connection_takes_all_show() {
    let (mut app, _way) = open("m-many");
    app.go(false, "bash", "bash");
    until("there", || app.panes().len() == 2, || format!("{:?}", app.panes()));
    for count in 1..=14 {
        assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), format!("%{count}"));
        app.say("prefix 8 c");
        until("another", || app.panes().contains(&far(1, count + 1)), || format!("{:?}\n{}", app.panes(), app.shows()));
    }
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), "%15");
}

/// As much as a long answer of an agent has.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn what_a_program_copies_there_is_in_the_clipboard_of_here_whole() {
    let (mut app, _way) = open("m-copy");
    app.go(true, "bash", "bash");
    app.until_names("there", &["home@1"]);
    app.heard("bash", "seq 20000 > lines");
    app.say("text printf '\\033]52;c;%s\\007' $(base64 -w 0 lines)");
    let lines: Vec<_> = (1..=20_000).map(|line| line.to_string()).collect();
    app.until_clipboard_has(&(lines.join("\n") + "\n"));
}

/// By the connection of the tab, while somebody types in it.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_picture_goes_by_the_ssh_of_the_tab_and_a_cut_leaves_nothing_of_it() {
    let (mut app, way) = open("m-files");
    let folder = app.folder.clone();
    let [picture, large] = ["picture", "large"].map(|name| folder.join(name));
    fs::write(&picture, b"\x89PNG\r\n\x1a\n and more").unwrap();
    let bytes: Vec<u8> =
        (0..25_000_000_u32).flat_map(|number| number.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    fs::write(&large, bytes).unwrap();
    let sum = |file: &Path| {
        let said = Command::new("cksum").stdin(fs::File::open(file).unwrap()).output().unwrap().stdout;
        String::from_utf8(said).unwrap().split_whitespace().collect::<Vec<_>>().join(" ")
    };
    app.go(true, "bash", "bash");
    app.until_names("there", &["home@1"]);
    app.heard("bash", "true");

    // Its file has this name, as the one of Claude Code, and nothing else is in front with it.
    app.say("text cp $(command -v bash) claude; ./claude -c 'while IFS= read -r line; do echo \"$line\"; done > got'");
    until("it runs", || on("bash", "cat got | wc -c") == "0" && running("bash", "[c]laude -c") == 1, || app.shows());
    thread::sleep(Duration::from_millis(500));
    app.say(&format!("copy-picture {}", picture.display()));
    for (file, act) in [(&picture, "down 9 v control".to_owned()), (&large, format!("drop {}", large.display()))] {
        let began = Instant::now();
        app.say(&act);
        app.say("text  and");
        let got = || on("bash", "tail -1 got");
        until("the line comes after it", || got().ends_with(" and"), || format!("{}\n{}", got(), app.shows()));
        println!("{} bytes and a line in {:.0?}", file.metadata().unwrap().len(), began.elapsed());
        assert_eq!(on("bash", "cksum < \"$(tail -1 got | sed 's/ and$//')\" | tr -s ' '"), sum(file));
        app.say("text next");
    }
    let count = || on("bash", "ls .local/state/sofya/files | wc -l");
    assert_eq!(count(), "2");

    let mut seen = 0;
    for cut in [Cut::Closed, Cut::Silent] {
        app.say(&format!("drop {}", large.display()));
        app.say("keys seen");
        until("it's on its way", || count() == "3", count);
        way.cut(cut);
        let began = Instant::now();
        // After half a minute of silence nobody is there any more.
        while count() != "2" && began.elapsed() < 2 * PATIENCE {
            thread::sleep(Duration::from_millis(100));
        }
        println!("{cut:?}, and gone after {:.0?}", began.elapsed());
        assert_eq!(count(), "2");
        way.mend();
        let lines = || on("bash", "grep -c back got");
        let before = lines();
        until(
            "the tab is back",
            || {
                app.say("text back");
                thread::sleep(Duration::from_millis(500));
                lines() != before
            },
            String::new,
        );
        assert_eq!(on("bash", "grep -c large got"), "1", "no path of what isn't there");
        seen += 1;
        assert_eq!(on("bash", "grep -o seen got | wc -l"), seen.to_string(), "what was typed before the cut");
    }
}
