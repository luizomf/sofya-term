//! All ways that two or three machines may be involved in a tab, with a real ssh to a container and back: by `sofya`
//! typed at the end of an ssh, by `--host`, and with the connection lost in the middle. Two users of the container,
//! `bash` and `zsh`, are two machines. `just test-far` sets this up.

mod bare;
mod lost;
mod printed;
mod restart;
mod slow;
mod splits;

use std::{
    io::{self, Read as _, Write as _},
    net::{Shutdown, TcpListener, TcpStream},
    os::unix::fs::PermissionsExt as _,
    sync::{Arc, Mutex, mpsc},
};

use super::{
    far::{far, install, until},
    *,
};

/// The connection to the container, which a test can cut.
#[derive(Clone, Default)]
struct Way(Arc<Mutex<Cable>>);

#[derive(Default)]
struct Cable {
    cut: Option<Cut>,
    /// How long everything is on its way, to either side.
    delay: Duration,
    /// How many bytes came from the container.
    carried: u64,
    ends: Vec<TcpStream>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Each side is told, and no new connection is accepted.
    Closed,
    /// Nothing gets through and nobody is told, as when a laptop goes to another network.
    Silent,
}

impl Way {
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
                for (from, to, comes) in
                    [(near.try_clone().unwrap(), there.try_clone().unwrap(), false), (there, near, true)]
                {
                    let way = mine.clone();
                    thread::spawn(move || way.carry(from, to, comes));
                }
            }
        });
        (way, port)
    }

    fn carry(&self, mut from: TcpStream, mut to: TcpStream, comes: bool) {
        let mut bytes = vec![0; 65536];
        let mut is_lost = false;
        let (sender, parts) = mpsc::channel::<(Instant, Vec<u8>)>();
        let out = thread::spawn(move || {
            for (when, part) in parts {
                thread::sleep(when.saturating_duration_since(Instant::now()));
                if to.write_all(&part).is_err() {
                    break;
                }
            }
            to
        });
        while let Ok(read @ 1..) = from.read(&mut bytes) {
            // What was lost once never arrives: the connection is over, though nobody knows.
            let mut cable = self.0.lock().unwrap();
            is_lost |= cable.cut == Some(Cut::Silent);
            cable.carried += if comes { read as u64 } else { 0 };
            let when = Instant::now() + cable.delay;
            drop(cable);
            if !is_lost && sender.send((when, bytes[..read].into())).is_err() {
                break;
            }
        }
        drop(sender);
        let to = out.join().unwrap();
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

    fn delay(&self, delay: Duration) {
        self.0.lock().unwrap().delay = delay;
    }

    fn carried(&self) -> u64 {
        self.0.lock().unwrap().carried
    }

    /// Waits until nothing comes for a while, but what says that the link is there.
    fn rest(&self) {
        let few = || {
            let before = self.carried();
            thread::sleep(Duration::from_millis(700));
            self.carried() - before < 300
        };
        until("nothing comes any more", few, || self.carried().to_string());
    }
}

fn real() -> PathBuf {
    env::var_os("SOFYA_TEST_SSH").expect("just test-far says where the ssh is").into()
}

/// What a line prints on that machine, by an ssh that is never cut.
fn on(host: &str, line: &str) -> String {
    let done = sofya_kernel::output(Command::new(real().join("ssh")).args([host, line])).unwrap();
    String::from_utf8(done.stdout).unwrap().trim_end().to_owned()
}

/// The sessions there, each with the number of its panes that show in a list, and the number of all panes.
fn there(host: &str) -> (Vec<String>, usize) {
    let listed = on(host, "sofya ls -F '#S'");
    let all = on(host, "ls ~/.local/state/sofya/panes | grep -c 'json$'");
    (listed.lines().map(ToOwned::to_owned).collect(), all.parse().unwrap_or(0))
}

/// Removes what an earlier test left there, which may have failed in the middle.
fn clear(host: &str) {
    on(host, "pkill sofya");
    until("nothing runs there", || running(host, "[s]ofya") == 0, || on(host, "ps -o user,args"));
    on(host, "rm -rf .local/state/sofya heard place");
}

/// How many programs of that user have this in their command line.
fn running(host: &str, what: &str) -> usize {
    on(host, &format!("ps -o user,args | grep -c '^{host} .*{what}'")).parse().unwrap()
}

/// Installs Sofya, and has the shells look in `far/bin` first: a login shell on a Mac begins with the system's folders.
fn prepare(folder: &Path) {
    install(&folder.join("home"));
    let line = format!("PATH={}:$PATH\n", folder.join("far/bin").display());
    fs::write(folder.join("home/.profile"), line).unwrap();
}

fn open(name: &str) -> (App, Way) {
    for host in ["bash", "zsh"] {
        clear(host);
    }
    let config = sofya_kernel::output(Command::new(real().join("ssh")).args(["-G", "bash"])).unwrap().stdout;
    let config = String::from_utf8(config).unwrap();
    let port = config.lines().find_map(|line| line.strip_prefix("port ")?.parse().ok()).unwrap();
    let (way, near) = Way::new(port);
    let app = App::open_with(name, |folder| {
        let bin = folder.join("far/bin");
        fs::create_dir_all(&bin).unwrap();
        let ssh = bin.join("ssh");
        // The way back isn't cut.
        let line = format!(
            "#!/bin/sh\ncase \" $* \" in *' here '* | *' bash-second '* | *' again '* | *' bare'*) ;; *) set -- -o Port={near} \"$@\";; esac\nexec {}/ssh \"$@\"\n",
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
    /// Types this until that machine gets it, as a user would who sees nothing happen. Returns what a shell there
    /// prints for a line.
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

    /// What the panes of this machine show, for whoever reads why a test failed.
    fn shows(&self) -> String {
        let shot = |pane: &u32| {
            let mut line = Command::new(SOFYA);
            line.args(["capture-pane", "-p", "-t", &format!("%{pane}")]).env("SOFYA_STATE_DIR", &self.folder);
            let said = sofya_kernel::output(&mut line).unwrap();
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
    // The host key, which no other machine has, is saved with it.
    let file = app.folder.join("machines.json");
    let known =
        || -> serde_json::Value { serde_json::from_slice(&fs::read(&file).unwrap_or_default()).unwrap_or_default() };
    let key = known()[0]["key"].as_str().unwrap_or_default().to_owned();
    assert!(key.starts_with("ssh-") || key.starts_with("ecdsa-"), "{:?}", known());
    app.say("text sofya new -s one");
    until("a session", || app.panes().contains(&far(1, 2)), || format!("{:?}", app.panes()));
    app.heard("bash", "true");
    let tabs = app.panes().len();
    app.go(true, "bash-too", "bash");
    until("the other one", || app.panes().contains(&far(1, 1)), || format!("{:?}", app.panes()));
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), "%1");
    assert_eq!((app.panes().len(), there("bash")), (tabs, (vec!["home".into(), "one".into()], 2)));
    // By another name of the same machine, from here: it has the same id and the same key.
    app.run(&["--host", "bash-too"]);
    let names = || known()[0]["ways"].to_string();
    until("that's a name of it", || names() == r#"[[["bash-too"]]]"#, names);
    assert_eq!((known().as_array().map(Vec::len), known()[0]["key"].as_str()), (Some(1), Some(&*key)), "one machine");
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

/// By default, an sshd allows ten sessions in one connection.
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

/// As large as a long answer of an agent.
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

/// It uses the connection of the tab, while somebody types there.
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
        let said = sofya_kernel::output(Command::new("cksum").arg(file)).unwrap().stdout;
        String::from_utf8(said).unwrap().split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    };
    app.go(true, "bash", "bash");
    app.until_names("there", &["home@1"]);
    app.heard("bash", "true");

    // The program has this name, as Claude Code does, and nothing else runs in front with it.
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
        // After half a minute of silence the connection is over.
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

/// The answers to this request from both addresses of `localhost`. None if nobody is there.
fn page(address: &str) -> [Option<String>; 2] {
    let (port, path) = address.strip_prefix("http://localhost:").unwrap().split_once('/').unwrap();
    ["127.0.0.1", "[::1]"].map(|here| {
        let mut to = TcpStream::connect(format!("{here}:{port}")).ok()?;
        write!(to, "GET /{path} HTTP/1.0\r\n\r\n").ok()?;
        let mut said = String::new();
        to.read_to_string(&mut said).ok()?;
        said.split_once("\r\n\r\n").map(|(_, page)| page.to_owned())
    })
}

/// Whether the other side closes this in time.
fn is_over(held: &mut TcpStream) -> bool {
    held.set_read_timeout(Some(PATIENCE)).unwrap();
    match io::copy(held, &mut io::sink()) {
        Ok(_) => true, // whatever was on its way
        Err(error) => error.kind() == io::ErrorKind::ConnectionReset,
    }
}

/// A page of `bash` that is open here, in a tab beside that of this machine. Its server only closes a connection after
/// its visitor has, as those do that keep them open.
struct Served {
    app: App,
    here: String,
    port: u16,
    address: String,
    /// A browser that keeps its connections.
    held: TcpStream,
    _way: Way,
}

/// Stops the program there that follows the list, or lets it go on. The brackets keep `pgrep` from finding the shell
/// that runs this.
const RELAY: &str = "pgrep -f '[s]ofya relay --orders' | xargs kill -";

fn serve(name: &str) -> Served {
    let (mut app, way) = open(name);
    let here = app.names().remove(0);
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let address = format!("http://localhost:{port}/a");
    app.go(false, "bash", "bash");
    app.until_names("there", &[&here, "home@1"]);
    app.heard("bash", "true");
    on("bash", &format!("nohup nc -lk -s 127.0.0.1 -p {port} -e cat >/dev/null 2>&1 &"));
    until("it's served", || on("bash", &format!("nc -z 127.0.0.1 {port} && echo yes")) == "yes", String::new);
    assert_eq!(app.open_by_click(&address), address);
    let mut held = TcpStream::connect(("127.0.0.1", port)).unwrap();
    held.write_all(b"a").unwrap();
    thread::sleep(Duration::from_millis(500)); // it gets there
    Served { app, here, port, address, held, _way: way }
}

impl Served {
    fn is_open(&self) -> bool {
        ["127.0.0.1", "[::1]"].iter().any(|here| TcpStream::connect(format!("{here}:{}", self.port)).is_ok())
    }

    /// Waits until the app and all its ssh have ended.
    fn until_nothing_is_left(&mut self, soon: Duration) {
        let began = Instant::now();
        until("the port is let go of", || !self.is_open(), String::new);
        assert!(began.elapsed() < soon, "after {:?}", began.elapsed());
        assert!(is_over(&mut self.held));
        let socket = format!("ControlPath={}", self.app.folder.display());
        let left = || {
            let all = sofya_kernel::output(Command::new("/bin/ps").args(["-axo", "pid,command"])).unwrap().stdout;
            let all = String::from_utf8_lossy(&all).into_owned();
            all.lines().filter(|line| line.contains(&socket)).map(ToOwned::to_owned).collect::<Vec<_>>()
        };
        until("no ssh of its is left here", || left().is_empty(), || left().join("\n"));
        until("nor what it ran there", || running("bash", "[s]ofya relay") == 0, || on("bash", "ps -o user,args"));
        on("bash", "pkill nc");
    }
}

const SOON: Duration = Duration::from_secs(2);

/// The app follows the machine until that has answered to the order to close the pane.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_page_ends_with_the_last_tab_of_its_machine_though_that_one_never_answers() {
    let mut served = serve("m-last");
    on("bash", &format!("{RELAY}STOP"));
    served.app.close_tab();
    served.app.until_names("only this machine", &[&served.here.clone()]);
    let began = Instant::now();
    until("the port is let go of", || !served.is_open(), String::new);
    assert!(began.elapsed() < SOON && is_over(&mut served.held));
    on("bash", &format!("{RELAY}CONT"));
    until("it did what it was told", || there("bash") == (vec![], 0), || format!("{:?}", there("bash")));
    served.app.quit();
    served.until_nothing_is_left(SOON);
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_page_ends_with_an_app_that_crashes() {
    let mut served = serve("m-crash");
    served.app.process.kill().unwrap();
    served.app.process.wait().unwrap();
    served.until_nothing_is_left(SOON);
}

/// The machine doesn't say whether somebody serves the other page.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_page_ends_with_an_app_that_quits_while_another_is_on_its_way() {
    let mut served = serve("m-click");
    served.app.say(&format!("text clear; yes '{}' | head -20; sleep 1000", served.address.replace("/a", "/b")));
    thread::sleep(Duration::from_secs(1));
    served.app.say("point 60 150");
    thread::sleep(Duration::from_millis(500));
    let sshd = "p=$(pgrep -f '[s]ofya relay --orders' | head -1); until grep -q '^Name:.*sshd' /proc/$p/status; do \
                p=$(awk '/^PPid/ {print $2}' /proc/$p/status); done; kill -";
    assert_eq!(on("bash", &format!("{sshd}STOP $p; echo $?")), "0");
    served.app.say("click 60 150 command");
    thread::sleep(Duration::from_millis(500));
    let began = Instant::now();
    served.app.quit();
    println!("it quits in {:.1?}", began.elapsed());
    until("the port is let go of", || !served.is_open(), String::new);
    // Its ssh waits for that machine, and gives up after 15 seconds.
    served.until_nothing_is_left(SOON);
    on("bash", "pkill -CONT -u bash sshd");
}

/// The server only listens to its own machine, as those for development do.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_page_of_there_opens_here_for_as_long_as_the_connection_of_the_tab() {
    let there = || ["there"; 2].map(|page| Some(page.to_owned()));
    let (mut app, way) = open("m-page");
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let address = format!("http://localhost:{port}/a?b=1");
    app.go(true, "bash", "bash");
    app.until_names("there", &["home@1"]);
    app.heard("bash", "true");

    let began = Instant::now();
    app.click_on(&address, |_| began.elapsed() > Duration::from_secs(4));
    assert_eq!(app.opened(), [""; 0], "nobody serves it yet");
    assert_eq!(page(&address), [None, None]);
    on("bash", &format!("mkdir -p www; printf there > www/a; busybox-extras httpd -p 127.0.0.1:{port} -h www"));
    assert_eq!(app.open_by_click(&address), address, "the same port, as nobody has it here");
    assert_eq!(page(&address), there());

    way.cut(Cut::Closed);
    until("the port is let go of", || page(&address) == [None, None], || format!("{:?}", page(&address)));
    way.mend();
    app.heard("bash", "true");
    // Something else took the port meanwhile.
    let mine = TcpListener::bind("0.0.0.0:0").unwrap();
    let taken = mine.local_addr().unwrap().port();
    on("bash", &format!("busybox-extras httpd -p 127.0.0.1:{taken} -h www"));
    assert_eq!(app.open_by_click(&address), address, "by the new connection");
    let other = app.open_by_click(&format!("http://localhost:{taken}/a"));
    assert_ne!(other, format!("http://localhost:{taken}/a"));
    assert_eq!((page(&address), page(&other)), (there(), there()));
    assert_eq!(app.open_by_click(&format!("http://localhost:{taken}/a")), other, "by the port that it has");

    // From the third machine, whose connection ends at the second, which has a page at that port too: the wrong one.
    app.go(true, "zsh", "zsh");
    app.until_names("the third", &["home@2"]);
    app.heard("zsh", "true");
    let _ = fs::remove_file(app.folder.join("opened"));
    let began = Instant::now();
    app.click_on(&address, |_| began.elapsed() > Duration::from_secs(4));
    assert_eq!(app.opened(), [""; 0]);
    app.back();
    app.until_names("one step back", &["home@1"]);
    app.heard("zsh", "true"); // by the ssh that is still in front, in a tab of the second
    assert_eq!(app.open_by_click(&address), address);

    // An open connection to the page keeps nothing alive.
    let mut held = TcpStream::connect(("127.0.0.1", port)).unwrap();
    app.quit();
    until("no port is left", || page(&address) == [None, None] && page(&other) == [None, None], String::new);
    assert!(is_over(&mut held));
    until("no ssh is left there", || running("bash", "[s]ofya relay") == 0, || on("bash", "ps -o user,args"));
    on("bash", "pkill httpd");
}

/// It has the id of a machine that has a tab, but it's at a new name, and ssh got another key from it. It was once
/// taken for that machine, and got its tabs while that was away.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_new_name_with_the_word_of_a_machine_and_another_key_is_a_machine_of_its_own() {
    let (mut app, _way) = open("m-key");
    app.go(false, "bash", "bash");
    until("a tab there", || app.panes().contains(&far(1, 1)), || format!("{:?}", app.panes()));
    app.heard("bash", "true");
    app.run(&["--host", "bash-second"]);
    until(
        "a tab of another machine",
        || app.panes().iter().any(|pane| pane >> 20 == 2),
        || format!("{:?}", app.panes()),
    );
    let saved = fs::read(app.folder.join("machines.json")).unwrap();
    let known: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let of = |at: usize, what: &str| known[at][what].to_string();
    assert_eq!(
        (of(0, "id"), of(0, "way"), of(1, "way")),
        (of(1, "id"), r#"[["bash"]]"#.into(), r#"[["bash-second"]]"#.into())
    );
    assert!(of(0, "key") != of(1, "key") && of(1, "key").starts_with("\"ssh-ed25519 "), "{known}");
}
