//! The commands with `--host`. Here a script takes the place of ssh, and the machine is a folder. `just test-far` runs
//! the same tests with a real ssh to a container, where a link can also be cut.

use std::{
    collections::BTreeMap,
    io::{BufRead as _, BufReader, Read, Seek as _, Write as _},
    iter,
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, ChildStdin, ChildStdout},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, kill_process},
};
use sofya_cli::{Beginning, Greeting, Landed, News, Order, Ordered, Parcel, Ready, hear};
use sofya_panes::text::quote;
use sofya_wire::{Action, Colors, Frame, Inbox, Key, Reply, Request, Size, pack, shared};

use super::*;

/// Every character that a shell on the way could treat as its own.
const ODD: &str = "it's \"$HOME\" $(touch never) `touch never` \\ \\\\ 'a\\'b' * ~ !! ; & | # %\n\ttwo é \u{1f980}";

pub struct Far {
    near: Home,
    /// The machine, when it's only a folder.
    pub(super) folder: Option<Home>,
    /// The folder with the `ssh` to use.
    bin: PathBuf,
}

impl Far {
    pub(super) fn new(name: &str) -> Self {
        let near = Home::new(&format!("{name}-n"));
        if let Some(bin) = env::var_os("SOFYA_TEST_SSH") {
            return Self { near, folder: None, bin: bin.into() };
        }
        let folder = PathBuf::from("/tmp").join(format!("sofya-cli-{name}-f-{}", std::process::id()));
        let bin = folder.join(".local/bin");
        fs::create_dir_all(&bin).unwrap();
        let folder = folder.canonicalize().unwrap();
        let sofya = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli"));
        // Copies and not links: a link may lead to a folder like Desktop, and macOS asks before a login's program may
        // use that.
        let turn = sofya_kernel::alone();
        fs::copy(sofya.with_file_name("sofya-server"), bin.join("sofya-server")).unwrap();
        fs::copy(sofya, bin.join("sofya")).unwrap();
        drop(turn);
        fs::write(folder.join(".zshrc"), "").unwrap(); // or zsh offers to make one
        let list = List::at(&folder.join("state")).unwrap();
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/commands");
        Self { near, folder: Some(Home { folder, list }), bin }
    }

    /// A host for each shell that is installed, with the same name.
    pub(super) fn hosts(&self) -> Vec<&'static str> {
        let is_here = |shell: &&str| finish(Command::new("which").arg(shell)).status.success();
        ["bash", "zsh", "fish"].into_iter().filter(|shell| self.folder.is_none() || is_here(shell)).collect()
    }

    fn prepare(&self, mut command: Command) -> Command {
        let path = env::var_os("PATH").unwrap();
        let path = env::join_paths(iter::once(self.bin.clone()).chain(env::split_paths(&path))).unwrap();
        command.env("PATH", path);
        if let Some(far) = &self.folder {
            command.env("FAR_HOME", &far.folder);
        }
        command
    }

    pub(super) fn command(&self, host: &str, line: &[&str]) -> Command {
        self.prepare(self.near.command(None, &[&["--host", host], line].concat()))
    }

    pub(super) fn run(&self, host: &str, line: &[&str]) -> Result<String, (i32, String)> {
        said(finish(&mut self.command(host, line)))
    }

    /// Runs a line in the shell of that host, without `sofya`.
    fn shell(&self, host: &str, line: &str) -> String {
        let mut ssh = self.prepare(Command::new(self.bin.join("ssh")));
        said(finish(ssh.args(["--", host, line]).stdin(Stdio::null()))).unwrap_or_default()
    }

    fn until(&self, what: &str, done: impl FnMut() -> bool) {
        self.near.until(what, done);
    }

    fn window(&self, host: &str, target: &str) -> Window {
        Window::open(self.command(host, &["relay", target]))
    }
}

fn said(Output { status, stdout, stderr }: Output) -> Result<String, (i32, String)> {
    let [out, wrong] = [stdout, stderr].map(|said| String::from_utf8(said).unwrap().trim_end().to_owned());
    if status.success() { Ok(out) } else { Err((status.code().unwrap_or(-1), wrong)) }
}

/// What a window does with a relay, without drawing.
struct Window {
    ssh: Child,
    greeting: Greeting,
    to: ChildStdin,
    from: ChildStdout,
    inbox: Inbox,
    frame: Frame,
}

impl Window {
    fn open(mut relay: Command) -> Self {
        let mut ssh = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (to, mut from) = (ssh.stdin.take().unwrap(), ssh.stdout.take().unwrap());
        let greeting: Greeting = hear(&mut from).unwrap();
        let mut window = Self { ssh, greeting, to, from, inbox: Inbox::default(), frame: Frame::default() };
        window.ask(&Request::Hello(shared(&window.greeting.versions).unwrap()));
        window.ask(&Request::Seen);
        let colors = Colors { foreground: [1; 3], background: [2; 3], cursor: [3; 3], palette: [[4; 3]; 16] };
        window.ask(&Request::Attach { size: Size { cols: 80, rows: 24, cell: [10, 20] }, colors: Box::new(colors) });
        window
    }

    fn ask(&mut self, request: &Request) {
        let mut bytes = vec![];
        pack(request, &mut bytes).unwrap();
        self.to.write_all(&bytes).unwrap();
    }

    fn type_in(&mut self, text: &str) {
        self.ask(&Request::Text(text.into()));
    }

    fn step(&mut self) -> bool {
        loop {
            match self.inbox.take().unwrap() {
                Some(Reply::Screen(screen)) => {
                    self.frame.apply(*screen);
                    self.ask(&Request::Seen);
                    return true;
                }
                Some(_) => return true,
                None => {
                    let left = Timespec::try_from(3 * PATIENCE).unwrap();
                    let heard = poll(&mut [PollFd::new(&self.from, PollFlags::IN)], Some(&left)).unwrap();
                    assert!(heard > 0, "nothing more came, and nothing ended:\n{}", self.frame.text());
                    if !self.inbox.fill(&mut self.from).unwrap() {
                        return false;
                    }
                }
            }
        }
    }

    fn see(&mut self, wanted: &str) {
        let end = Instant::now() + PATIENCE;
        while !self.frame.text().contains(wanted) {
            assert!(self.step() && Instant::now() < end, "{wanted:?} never came:\n{}", self.frame.text());
        }
    }

    fn cut(mut self) {
        self.ssh.kill().unwrap();
        self.ssh.wait().unwrap();
    }
}

struct Sender {
    ssh: Child,
    to: ChildStdin,
    from: ChildStdout,
}

impl Sender {
    fn new(far: &Far, host: &str) -> Self {
        let mut relay = far.command(host, &["relay", "--files"]);
        let mut ssh = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (to, mut from) = (ssh.stdin.take().unwrap(), ssh.stdout.take().unwrap());
        let Ready { ready, room } = hear(&mut from).unwrap();
        assert!(ready.len() == 32 && room > 0, "which machine it is, and that there's room");
        Self { ssh, to, from }
    }

    fn begin(&mut self, name: &str, size: usize, bytes: &[u8]) {
        let mut line = serde_json::to_vec(&Parcel { name: name.into(), size: size as u64 }).unwrap();
        line.push(b'\n');
        self.to.write_all(&line).unwrap();
        self.to.write_all(bytes).unwrap();
    }

    fn send(&mut self, name: &str, bytes: &[u8]) -> String {
        self.begin(name, bytes.len(), bytes);
        hear::<Landed>(&mut self.from).unwrap().landed
    }
}

#[test]
fn a_file_lands_there_whole_by_its_name_or_not_at_all() {
    let far = Far::new("files");
    let large: Vec<u8> =
        (0..5_000_000_u32).flat_map(|number| number.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    let sum = |bytes: &[u8]| {
        let mut cksum =
            sofya_kernel::start(Command::new("cksum").stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        cksum.stdin.take().unwrap().write_all(bytes).unwrap();
        said(cksum.wait_with_output().unwrap()).unwrap()
    };
    for host in far.hosts() {
        let quoted = |path: &str| quote(path.as_ref()).into_string().unwrap();
        let there = |line: &str| far.shell(host, line).split_whitespace().collect::<Vec<_>>().join(" ");
        let mut sender = Sender::new(&far, host);
        let names = [&ODD.replace('/', "")[..60], "-rf", "Screenshot at 10.00.00\u{202f}AM.png", "empty", "large"];
        let mut folder = String::new();
        for name in names {
            let bytes = match name {
                "empty" => &[][..],
                "large" => &large,
                _ => name.as_bytes(),
            };
            let path = sender.send(name, bytes);
            let (own, last) = path.rsplit_once('/').unwrap();
            assert_eq!(last, name.replace(['\n', '\t'], "_"), "{host}");
            assert_eq!(there(&format!("cksum < {}", quoted(&path))), sum(bytes), "{host}: {name:?}");
            // A folder may pass its group on, which shows as an S and gives no access.
            let others = |path: &str| there(&format!("ls -ld {}", quoted(path)))[4..10].replace('S', "-");
            assert_eq!([others(&path), others(own)], ["------"; 2], "{host}: only its user reads it");
            own.rsplit_once('/').unwrap().0.clone_into(&mut folder);
        }
        drop(sender.to);
        assert!(sender.ssh.wait().unwrap().success(), "{host}: that was all");

        let count = || there(&format!("ls {}", quoted(&folder))).split(' ').count();
        let before = count();
        let mut sender = Sender::new(&far, host);
        sender.begin("cut", large.len() + 1, &large);
        far.until("it's on its way", || count() == before + 1);
        if far.folder.is_some() {
            drop(sender.to); // the script that stands for ssh would wait for more input
        } else {
            sender.ssh.kill().unwrap();
        }
        far.until("nothing is left of it", || count() == before);
        sender.ssh.wait().unwrap();
        assert_eq!(far.run(host, &["relay", "--later"]).unwrap_err().0, 2, "what a newer one asks of this one");
        far.shell(host, &format!("rm -rf {}", quoted(&folder)));
    }
}

#[test]
fn what_is_typed_arrives_as_it_was_whatever_the_shell_there() {
    let far = Far::new("odd");
    for host in far.hosts() {
        let given = format!("ODD={ODD}");
        let script = "printf %s \"$ODD\" > odd-given; stty -echo; echo ready; cat > odd-typed; echo over; sleep 60";
        far.run(host, &["new", "-d", "-s", "odd", "-e", &given, script]).unwrap();
        assert_eq!(far.run(host, &["wait-window", "-t", "odd", "--text", "ready"]).unwrap(), "found", "{host}");
        far.run(host, &["type", "-t", "odd", ODD]).unwrap();
        far.run(host, &["send-keys", "-t", "odd", "Enter", "C-d"]).unwrap();
        assert_eq!(far.run(host, &["wait-window", "-t", "odd", "--text", "over"]).unwrap(), "found", "{host}");
        assert_eq!(far.shell(host, "cat odd-given"), ODD, "{host}");
        assert_eq!(far.shell(host, "cat odd-typed"), ODD, "{host}");
        assert_eq!(far.shell(host, "ls never"), "", "{host}");
        far.run(host, &["kill-session", "-t", "odd"]).unwrap();
    }
}

#[test]
fn a_command_ends_there_as_it_would_here() {
    let far = Far::new("codes");
    let code = |line: &[&str]| far.run("bash", line).unwrap_err();
    assert_eq!(far.run("bash", &["new", "-dP", "-s", "codes"]).unwrap(), "codes:1");
    assert_eq!(code(&["new", "-d", "-s", "codes"]), (1, "sofya: there's a session codes already".into()));
    assert_eq!(code(&["wait-window", "-t", "codes", "--for", "x"]).0, 2);
    let pane = far.run("bash", &["new", "-dP", "-s", "codes-late", "-F", "#{pane_id}", "sleep 60"]).unwrap();
    assert_eq!(code(&["wait-window", "-t", &pane, "--timeout", "0.2"]).0, 124);
    // These are refused here, without an ssh.
    for line in [&["swap-pane"][..], &["lss"], &["-e", "ls"], &["--host", "bash", "ls"]] {
        let (code, why) = far.run("nowhere", line).unwrap_err();
        assert!(code == 2 && !why.is_empty(), "{line:?}: {code} {why}");
    }
    let (code_alone, why) = far.run("nowhere", &[]).unwrap_err();
    assert!(code_alone == 1 && why.contains("nowhere"), "a tab is for an app, and there's none: {why}");
    assert_eq!(far.run("nowhere", &["ls"]).unwrap_err().0, 255, "as ssh says that there's no way there");
    // It needs a terminal, and ssh gives none to a command.
    let (code, why) = code(&["attach", "-t", "codes"]);
    assert!(code == 1 && why.contains("ssh -t"), "{why}");
    far.run("bash", &["kill-session", "-t", "codes"]).unwrap();
    far.run("bash", &["kill-session", "-t", "codes-late"]).unwrap();
}

#[test]
fn a_file_is_typed_there_whole_or_not_at_all() {
    let far = Far::new("whole");
    let script = "stty -echo; echo ready; cat > whole; echo over; sleep 60";
    far.run("bash", &["new", "-d", "-s", "whole", script]).unwrap();
    far.run("bash", &["wait-window", "-t", "whole", "--text", "ready"]).unwrap();
    let path = far.near.folder.join("text");
    let text = format!("{ODD}\n").repeat(3000);
    fs::write(&path, &text).unwrap();
    // As when a cut link brought only a part of the text.
    let part = far.shell("bash", "printf half | PATH=~/.local/bin:$PATH sofya type -t whole --bytes 9 2>&1; echo $?");
    assert!(part.contains("only a part") && part.ends_with('1'), "{part}");
    let done = finish(far.command("bash", &["type", "-t", "whole"]).stdin(fs::File::open(&path).unwrap()));
    assert!(done.status.success(), "{done:?}");
    // A command that needs no input leaves it unread, so it can run in a loop over hosts.
    let mut input = fs::File::open(&path).unwrap();
    let done = finish(far.command("bash", &["ls"]).stdin(input.try_clone().unwrap()));
    assert!(done.status.success() && input.stream_position().unwrap() == 0, "{done:?}");
    far.run("bash", &["send-keys", "-t", "whole", "C-d"]).unwrap();
    far.run("bash", &["wait-window", "-t", "whole", "--text", "over"]).unwrap();
    assert!(far.shell("bash", "cat whole") == text.trim_end(), "not what it was");
    far.run("bash", &["kill-session", "-t", "whole"]).unwrap();
}

#[test]
fn a_window_here_shows_a_shell_that_is_there_and_goes_on_without_it() {
    let far = Far::new("shown");
    for host in far.hosts() {
        far.run(host, &["new", "-d", "-s", "shown"]).unwrap(); // it sleeps, and is woken by whoever shows it
        let mut first = far.window(host, "shown");
        // One line at a time: a shell may drop what was typed ahead for the next one.
        first.type_in("exec env PS1='re''ady> ' sh\r");
        first.see("\nready>");
        first.type_in("n=0; echo now; while read -r w; do n=$((n+1)); echo \"$w number $n\"; done\r");
        first.see("\nnow");
        first.type_in("line\r");
        first.see("line number 1");
        first.cut();
        far.run(host, &["type", "-t", "shown", "--enter", "--no-wait", "--anyway", "alone"]).unwrap();
        let mut again = far.window(host, "shown");
        again.see("alone number 2");
        assert!(again.frame.text().contains("line number 1"), "{host}:\n{}", again.frame.text());
        again.type_in("back\r");
        again.see("back number 3");
        far.run(host, &["kill-session", "-t", "shown"]).unwrap();
        while again.step() {}
        assert!(again.ssh.wait().unwrap().success(), "{host}");
    }
    let (code, _) = far.run("bash", &["relay", "shown"]).unwrap_err();
    assert_eq!(code, 1, "there's no such window");
}

#[test]
fn a_relay_that_shows_nothing_leaves_a_window_that_wakes_again() {
    let far = Far::new("hollow");
    far.run("bash", &["new", "-d", "-s", "hollow"]).unwrap();
    let relay = finish(far.command("bash", &["relay", "hollow"]).stdin(Stdio::null()));
    assert!(relay.status.success(), "{relay:?}");
    far.until("sleep", || far.run("bash", &["list-windows", "-t", "hollow"]).unwrap().contains(" asleep "));
    // Without a history to write when it ends, since the folder may be gone.
    far.run("bash", &["type", "-t", "hollow", "--enter", "--no-wait", "unset HISTFILE; echo o''ver"]).unwrap();
    assert_eq!(far.run("bash", &["wait-window", "-t", "hollow", "--text", "over"]).unwrap(), "found");
    far.run("bash", &["kill-session", "-t", "hollow"]).unwrap();
}

#[test]
fn whoever_follows_a_machine_hears_what_changes_in_it() {
    let far = Far::new("news");
    far.run("bash", &["new", "-d", "-s", "news-a"]).unwrap();
    let mut relay =
        sofya_kernel::start(far.command("bash", &["relay"]).stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
    let mut lines = BufReader::new(relay.stdout.take().unwrap());
    let first: News = hear(&mut lines).unwrap();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || while hear::<News>(&mut lines).is_ok_and(|news| tell.send(news).is_ok()) {});
    let until = |what: &str, done: &dyn Fn(&News) -> bool| {
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let news = told.recv_timeout(left).unwrap_or_else(|_| panic!("it never told of {what}"));
            assert_eq!(news.machine, first.machine);
            let is_timed = news.windows.iter().any(|window| window.since.is_some());
            assert_eq!(news.clock.is_some(), is_timed, "a line says what its clock shows when it says since when");
            if done(&news) {
                return news;
            }
        }
    };
    let slept = first.windows.iter().find(|window| window.pane.session == "news-a").unwrap();
    assert!(!slept.awake && slept.status.is_none());
    far.run("bash", &["new", "-d", "-s", "news-b", "printf '\\033]2;a title\\007'; exec sleep 60"]).unwrap();
    let titled = |news: &News| {
        news.windows.iter().any(|window| window.status.as_ref().is_some_and(|status| status.title == "a title"))
    };
    let news = until("the title", &titled);
    assert!(news.windows.iter().all(|window| window.number != slept.number), "nothing changed in that one");
    far.run("bash", &["rename-session", "-t", "news-a", "news-c"]).unwrap();
    until("the new name", &|news| news.windows.iter().any(|window| window.pane.session == "news-c"));
    far.run("bash", &["kill-session", "-t", "news-b"]).unwrap();
    until("the end", &|news| !news.gone.is_empty());
    relay.kill().unwrap();
    relay.wait().unwrap();
    far.run("bash", &["kill-session", "-t", "news-c"]).unwrap();
}

/// The orders that a tab sends. An answer never comes before the change that it's about.
#[test]
fn a_machine_does_what_it_is_told_by_the_one_who_follows_it() {
    let far = Far::new("orders");
    let relay = &mut far.command("bash", &["relay", "--orders"]);
    let mut relay = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
    let (mut to, from) = (relay.stdin.take().unwrap(), &mut BufReader::new(relay.stdout.take().unwrap()));
    let first: News = hear(from).unwrap();
    let mut windows: BTreeMap<_, _> = first.windows.into_iter().map(|window| (window.number, window)).collect();
    let mut order = |id: u64, order: Order| {
        let line = serde_json::to_string(&Ordered { id, order }).unwrap();
        writeln!(to, "{line}").unwrap();
        loop {
            let news: News = hear(from).unwrap();
            windows.extend(news.windows.into_iter().map(|window| (window.number, window)));
            windows.retain(|number, _| !news.gone.contains(number));
            if let Some(answer) = news.answers.into_iter().next() {
                assert_eq!(answer.id, id);
                return (answer, windows.clone());
            }
        }
    };
    let (began, windows) = order(1, Order::Begin(Beginning { folder: Some("/usr".into()), ..Beginning::default() }));
    let one = began.pane.unwrap();
    assert_eq!((began.wrong, windows[&one].pane.folder.as_deref()), (None, Some(Path::new("/usr"))));
    let (began, windows) = order(2, Order::Begin(Beginning { like: Some(one), beside: true, ..Beginning::default() }));
    let two = began.pane.unwrap();
    assert_eq!(windows[&one].pane.session, windows[&two].pane.session);
    assert_eq!(windows[&two].pane.folder.as_deref(), Some(Path::new("/usr")));
    let (_, windows) = order(3, Order::NameSession(two, "orders".into()));
    assert!([one, two].iter().all(|number| windows[number].pane.session == "orders"));
    let (answer, _) = order(4, Order::NameSession(two, "a:b".into()));
    assert!(answer.wrong.is_some());
    let (_, windows) = order(5, Order::NameWindow(one, "tea".into()));
    assert_eq!(windows[&one].pane.name, "tea");
    let (_, windows) = order(6, Order::Swap(one, two));
    assert!(windows[&one].pane.order > windows[&two].pane.order);
    let (_, windows) = order(7, Order::Close(one));
    assert!(windows.contains_key(&one), "it has a name");
    let (_, windows) = order(8, Order::End(one));
    assert!(!windows.contains_key(&one));
    let named = Beginning { like: Some(two), name: Some("compost".into()), ..Beginning::default() };
    let (began, windows) = order(9, Order::Begin(named));
    let three = began.pane.unwrap();
    let pane = &windows[&three].pane;
    assert_eq!((pane.session.as_str(), &pane.automatic), ("compost", &None), "its user said how it's called");
    assert_eq!(pane.folder.as_deref(), Some(Path::new("/usr")));
    order(10, Order::End(three));
    let (_, windows) = order(11, Order::End(two));
    assert!(!windows.contains_key(&two));
    writeln!(to, r#"{{"id":12,"order":{{"Later":1}}}}"#).unwrap();
    let news: News = hear(from).unwrap();
    assert!(news.answers[0].wrong.as_ref().is_some_and(|wrong| wrong.contains("older")), "{news:?}");
    drop(to);
    relay.wait().unwrap(); // nobody orders any more
}

#[test]
fn a_window_that_closes_goes_though_the_one_who_showed_it_is_slow_to_leave() {
    let far = Far::new("slow");
    let relay = &mut far.command("bash", &["relay", "--orders"]);
    let mut relay = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
    let (mut to, from) = (relay.stdin.take().unwrap(), &mut BufReader::new(relay.stdout.take().unwrap()));
    let mut tell = |id: u64, order: Order| writeln!(to, "{}", serde_json::to_string(&Ordered { id, order }).unwrap());
    tell(1, Order::Begin(Beginning::default())).unwrap();
    let mut answered = |wanted: u64| {
        loop {
            let news: News = hear(from).unwrap();
            if let Some(answer) = news.answers.into_iter().find(|answer| answer.id == wanted) {
                return answer.pane;
            }
        }
    };
    let pane = answered(1).unwrap();
    let Window { mut ssh, to: typed, from: shown, .. } = far.window("bash", &format!("%{pane}"));
    thread::sleep(Duration::from_secs(4)); // until then it may stay only because it just began
    tell(2, Order::Close(pane)).unwrap();
    thread::sleep(Duration::from_secs(3));
    drop((typed, shown));
    ssh.wait().unwrap();
    answered(2);
    let left = far.run("bash", &["lsw", "-aF", "#{pane_id}"]).unwrap_or_default();
    assert!(!left.lines().any(|line| line == format!("%{pane}")), "{left}");
    drop(to);
    relay.wait().unwrap();
}

#[test]
fn what_was_told_to_close_does_though_whoever_said_it_is_gone() {
    let far = Far::new("gone");
    let relay = &mut far.command("bash", &["relay", "--orders"]);
    let mut relay = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
    let (mut to, mut from) = (relay.stdin.take().unwrap(), BufReader::new(relay.stdout.take().unwrap()));
    writeln!(to, r#"{{"id":1,"order":{{"Begin":{{"folder":null,"like":null,"beside":false}}}}}}"#).unwrap();
    let pane = iter::repeat_with(|| hear::<News>(&mut from).unwrap())
        .find_map(|news| news.answers.into_iter().next())
        .and_then(|answer| answer.pane)
        .unwrap();
    // The server waits for a window that never comes, and gives up.
    let window = &mut far.command("bash", &["relay", &format!("%{pane}")]);
    let mut window = sofya_kernel::start(window.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
    let _: Greeting = hear(window.stdout.as_mut().unwrap()).unwrap();
    drop((window.stdin.take(), window.stdout.take()));
    window.wait().unwrap();
    writeln!(to, r#"{{"id":2,"order":{{"Close":{pane}}}}}"#).unwrap();
    drop((to, from));
    let left = || far.run("bash", &["lsw", "-aF", "#{pane_id}"]).unwrap_or_default();
    far.until("it closed", || !left().lines().any(|line| line == format!("%{pane}")));
    relay.wait().unwrap();
}

#[test]
fn a_machine_is_one_by_any_of_its_names() {
    let far = Far::new("names");
    let machine = |host: &str| {
        let mut relay =
            sofya_kernel::start(far.command(host, &["relay"]).stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
        let news: News = hear(relay.stdout.as_mut().unwrap()).unwrap();
        relay.kill().unwrap();
        relay.wait().unwrap();
        news.machine
    };
    assert_eq!(machine("bash"), machine("bash-too"));
    assert_ne!(machine("bash"), far.near.list.machine().unwrap());
}

/// Only then does its keychain open, as in a window that the app starts.
#[cfg(target_os = "macos")]
#[test]
fn a_window_that_an_ssh_wakes_on_a_mac_belongs_to_the_login_on_its_screen() {
    let far = Far::new("login");
    let screen = format!("gui/{}", rustix::process::geteuid().as_raw());
    let is_here = finish(Command::new("launchctl").args(["print", &screen])).status.success();
    if far.folder.is_none() || !is_here {
        return; // the machine is no Mac, or nobody is logged in
    }
    let script = "launchctl managername; exec sleep 60";
    far.run("bash", &["new", "-d", "-s", "login", "-e", "A=b c", script]).unwrap();
    assert_eq!(far.run("bash", &["wait-window", "-t", "login", "--text", "Aqua"]).unwrap(), "found");
    // Other tests may be starting servers at the same time.
    far.until("have no job", || {
        let jobs = finish(Command::new("launchctl").arg("list")).stdout;
        !String::from_utf8_lossy(&jobs).contains("sofya-start")
    });
    far.run("bash", &["kill-session", "-t", "login"]).unwrap();
    let state = far.folder.as_ref().unwrap().list.state().to_owned();
    let left = fs::read_dir(state).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
    let left: Vec<_> = left.filter(|name| name.contains("start")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn who_gives_up_waiting_here_gives_up_there() {
    let far = Far::new("give-up");
    far.run("bash", &["new", "-d", "-s", "give-up", "sleep 100"]).unwrap();
    let mut waits =
        sofya_kernel::start(far.command("bash", &["wait-window", "-t", "give-up"]).stdout(Stdio::piped())).unwrap();
    let there = || far.shell("bash", "pgrep -f '[w]ait-window.*give-up'");
    far.until("wait there", || !there().is_empty());
    // Like Ctrl+C. A job in the background has its children ignore that signal, so this sends another.
    kill_process(Pid::from_child(&waits), Signal::TERM).unwrap();
    waits.wait().unwrap();
    far.until("stop there", || there().is_empty());
    far.run("bash", &["kill-session", "-t", "give-up"]).unwrap();
}

/// As when a laptop moves to another network: nothing announces it, and each side has to find out.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_link_that_goes_silent_is_given_up_and_what_ran_there_is_found_again() {
    let far = Far::new("silent");
    far.run("bash", &["new", "-d", "-s", "silent", "n=0; while read -r w; do n=$((n+1)); echo \"$w $n\"; done"])
        .unwrap();
    let port = finish(far.prepare(Command::new(far.bin.join("ssh"))).args(["-G", "bash"])).stdout;
    let port: u16 = port.lines().find_map(|line| line.unwrap().strip_prefix("port ")?.parse().ok()).unwrap();
    let silent = Arc::new(AtomicBool::new(false));
    let middle = forward(port, Arc::clone(&silent));
    // The first `ssh` in the path goes through a port that this test can silence, and calls the real one.
    let bin = far.near.folder.join("bin");
    fs::create_dir(&bin).unwrap();
    let script = format!("#!/bin/sh\nexec '{}/ssh' -o Port={middle} \"$@\"\n", far.bin.display());
    let turn = sofya_kernel::alone();
    fs::write(bin.join("ssh"), script).unwrap();
    drop(turn);
    fs::set_permissions(bin.join("ssh"), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let mut relay = far.command("bash", &["relay", "silent"]);
    let path = [bin.into_os_string(), env::var_os("PATH").unwrap()].join(std::ffi::OsStr::new(":"));
    let mut window = Window::open(std::mem::replace(relay.env("PATH", path), Command::new("true")));
    window.type_in("one\r");
    window.see("one 1");
    silent.store(true, Ordering::Relaxed);
    let began = Instant::now();
    // A new window gets in at once, though the server still counts on the old one.
    let mut again = far.window("bash", "silent");
    again.see("one 1");
    again.type_in("two\r");
    again.see("two 2");
    assert!(began.elapsed() < Duration::from_secs(5));
    while window.step() {}
    let (given_up, code) = (began.elapsed(), window.ssh.wait().unwrap().code());
    println!("given up after {given_up:.1?}");
    assert!(code == Some(255) && given_up < Duration::from_secs(25), "{code:?} after {given_up:?}");
    // The relay of the dead link ends by itself after a silence, on the other machine too.
    let (began, relays) = (Instant::now(), "ps -o args | grep -c '[r]elay silent' || :");
    let mut left = far.shell("bash", relays);
    while left != "0" {
        assert!(began.elapsed() < Duration::from_secs(40), "{left} are still there");
        thread::sleep(Duration::from_millis(500));
        left = far.shell("bash", relays);
    }
    while again.step() {}
    assert_eq!(again.ssh.wait().unwrap().code(), Some(255), "it's a link that was cut, and no shell that ended");
    far.run("bash", &["kill-session", "-t", "silent"]).unwrap();
}

/// Forwards a port, and carries nothing once told to be silent.
fn forward(port: u16, silent: Arc<AtomicBool>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let middle = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (near, _) = listener.accept().unwrap();
        let there = TcpStream::connect(("127.0.0.1", port)).unwrap();
        for (mut from, mut to) in [(near.try_clone().unwrap(), there.try_clone().unwrap()), (there, near)] {
            let silent = Arc::clone(&silent);
            thread::spawn(move || {
                let mut bytes = [0; 1 << 14];
                while let Ok(size @ 1..) = from.read(&mut bytes) {
                    while silent.load(Ordering::Relaxed) {
                        thread::sleep(PATIENCE);
                    }
                    to.write_all(&bytes[..size]).unwrap();
                }
            });
        }
    });
    middle
}

#[test]
#[ignore = "numbers to read, and not to pass or fail: just test-far"]
fn how_long_a_window_takes() {
    let far = Far::new("numbers");
    let host = env::var("SOFYA_TEST_HOST").unwrap_or_else(|_| "bash".into());
    let median = |mut all: Vec<Duration>| {
        all.sort();
        (all[all.len() / 2], all[all.len() * 95 / 100])
    };
    far.run(&host, &["new", "-d", "-s", "numbers", "stty -echo; printf ready; exec cat"]).unwrap();
    far.run(&host, &["wait-window", "-t", "numbers", "--text", "ready"]).unwrap();
    let opened = (0..10).map(|_| {
        let began = Instant::now();
        let mut window = far.window(&host, "numbers");
        window.see("ready");
        let took = began.elapsed();
        window.cut();
        took
    });
    let opened = median(opened.collect());
    let mut window = far.window(&host, "numbers");
    window.see("ready");
    let keys = (0..200).map(|number| {
        thread::sleep(Duration::from_millis(20));
        let word = format!("k{number:03}");
        let began = Instant::now();
        window.type_in(&format!("{word}\r"));
        window.see(&word);
        began.elapsed()
    });
    let keys = median(keys.collect());
    far.run(&host, &["kill-session", "-t", "numbers"]).unwrap();
    // How many screens still arrive after Ctrl+C in a flood of output. It's one command, since in a loop the shell may
    // miss the key between two.
    far.run(&host, &["new", "-d", "-s", "flood", "sh"]).unwrap();
    let mut window = far.window(&host, "flood");
    window.type_in("PS1='$ '; seq 1 1000000000\r");
    window.see("99");
    thread::sleep(Duration::from_secs(1));
    let ctrl_c = Key {
        code: "KeyC".into(),
        action: Action::Press,
        shift: false,
        ctrl: true,
        alt: false,
        plain: Some('c'),
        text: Some("c".into()),
    };
    let began = Instant::now();
    window.ask(&Request::Key(ctrl_c));
    window.type_in("echo o''ver\r");
    window.see("over");
    let flood = began.elapsed();
    far.run(&host, &["kill-session", "-t", "flood"]).unwrap();
    println!(
        "first screen {opened:.1?}, key to screen {keys:.2?} (the median, and 95 of 100), out of a flood {flood:.1?}"
    );
}
