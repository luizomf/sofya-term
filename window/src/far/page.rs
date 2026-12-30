//! A page that a program on another machine serves only to that one, as `http://localhost:5173`, open here. A port of this
//! machine goes there, by the connection that the tabs of that machine have: each time that the browser comes in, an ssh of its own takes it to the
//! port there.
//!
//! The port is Sofya's and not one that ssh has, which it does have a way for (`ssh -O forward`). That one is of the connection, which goes on
//! after the tab, and after Sofya, for as long as the browser has a page open. What's Sofya's is gone with it, however it ends.
//!
//! What's clicked may be from anybody. It gets nothing here: an address of that machine never opens as one of this one, and
//! what has a port of this one keeps it.

use std::{
    ffi::OsString,
    io::{self, BufRead as _, BufReader, ErrorKind},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Weak, mpsc},
    thread,
    time::Duration,
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// How a machine is called by itself, how to reach that there, and what to call it here. A program that says the fourth, or
/// the last, hears on every address that its machine has.
const ITSELF: [[&str; 3]; 5] = [
    ["localhost", "localhost", "localhost"],
    ["127.0.0.1", "127.0.0.1", "127.0.0.1"],
    ["[::1]", "[::1]", "[::1]"],
    ["0.0.0.0", "127.0.0.1", "localhost"],
    ["[::]", "localhost", "localhost"],
];
/// What ssh says, with `-v`, once somebody there took the connection. It says nothing else that tells.
const TAKEN: &str = "master session id";
/// And when nobody did.
const REFUSED: &str = "refused by peer";
/// How long the other machine has to say one or the other. After that the browser finds out.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long somebody here has to answer at a port. On the same machine it's at once, unless it hangs.
const MOMENT: Duration = Duration::from_millis(200);
/// Of ports that look free, when another program is faster.
const TRIES: usize = 3;
/// How many may be in at once by one port. A browser has six or so for a page, and an app may have 256 files open: whoever here
/// comes in without end takes none of those that the shells need.
const MOST: usize = 24;

/// The address of a page that a machine has for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Up to the name of the site.
    before: String,
    /// One of `ITSELF`.
    itself: [&'static str; 3],
    port: u16,
    /// From after the port on.
    rest: String,
}

impl Page {
    /// None for a page of anybody else.
    pub fn of(address: &str) -> Option<Self> {
        let schemes = [("http://", 80), ("https://", 443)];
        let (scheme, usual) = schemes.into_iter().find(|(scheme, _)| address.starts_with(scheme))?;
        // As a browser reads it: a \ is a /, and there may be any number of them before the name.
        let after = address[scheme.len()..].trim_start_matches(['/', '\\']);
        let (site, rest) = after.split_at(after.find(['/', '\\', '?', '#']).unwrap_or(after.len()));
        let (user, site) = site.split_at(site.rfind('@').map_or(0, |at| at + 1));
        let itself = ITSELF.into_iter().find(|[name, ..]| {
            let is_it = site.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
            is_it && matches!(site.as_bytes().get(name.len()), None | Some(b':'))
        })?;
        let port = match site[itself[0].len()..].strip_prefix(':').unwrap_or_default() {
            "" => usual,
            port if port.starts_with('+') => return None,
            port => port.parse().ok().filter(|port| *port != 0)?,
        };
        Some(Self { before: format!("{scheme}{user}"), itself, port, rest: rest.into() })
    }

    /// What its user knows it by.
    pub fn name(&self) -> String {
        format!("{}:{}", self.itself[0], self.port)
    }

    /// Where it is on its machine, as ssh wants it.
    pub fn there(&self) -> String {
        format!("{}:{}", self.itself[1], self.port)
    }

    /// The same page, by this port of this machine.
    pub fn here(&self, port: u16) -> String {
        format!("{}{}:{port}{}", self.before, self.itself[2], self.rest)
    }
}

/// The connection to a machine, as those that go by it see it.
#[derive(Clone, Debug)]
pub struct Shared {
    /// What runs ssh.
    program: OsString,
    pub socket: PathBuf,
    /// Only for whoever looks at what runs here.
    pub host: String,
}

impl Shared {
    pub fn new(socket: PathBuf, host: String) -> Self {
        Self { program: "ssh".into(), socket, host }
    }

    /// An ssh to this place there, for its input and its output. It has no settings of its user, and if the connection is gone
    /// it's not for this one to make another.
    fn ssh(&self, more: &[&str], there: &str) -> Command {
        let mut path = OsString::from("ControlPath=");
        path.push(&self.socket);
        let mut ssh = Command::new(&self.program);
        ssh.args(["-F", "none", "-o", "ProxyCommand=false", "-o"]).arg(path).args(more);
        ssh.args(["-W", there, "--", &self.host]);
        ssh
    }

    /// Whether somebody there answers at the place of this page. An error if there's no way to know, as the connection is gone.
    pub fn serves(&self, page: &Page) -> Result<bool, String> {
        self.serves_within(PATIENCE, page)
    }

    fn serves_within(&self, patience: Duration, page: &Page) -> Result<bool, String> {
        let mut ssh = self.ssh(&["-v"], &page.there());
        // Its input stays open: at the end of it, whoever is there may leave.
        ssh.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut ssh = sofya_kernel::start(&mut ssh).map_err(|error| format!("ssh: {error}"))?;
        let errors = ssh.stderr.take().ok_or("ssh says nothing")?;
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            let mut last = String::new();
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                if line.contains(TAKEN) {
                    return drop(tell.send(Ok(true))); // nobody waits any more if it's late
                }
                last = line;
            }
            let is_refused = last.contains(REFUSED);
            let _ = tell.send(if is_refused { Ok(false) } else { Err("the way there was cut".into()) }); // the same
        });
        let said = told.recv_timeout(patience).unwrap_or(Ok(true));
        let _ = ssh.kill(); // it may be over
        let _ = ssh.wait();
        said
    }
}

/// A port of this machine that goes to a page of another, on both of the addresses that `localhost` has here. It's let go of with this, and so is
/// whoever came in by it.
pub struct Port {
    pub number: u16,
    /// The thread that has it ends when this goes.
    _end: UnixStream,
}

impl Port {
    /// The same one as there if it can be, since pages know their own address. None if there's none to have.
    pub fn open(shared: Shared, page: &Page) -> Option<Self> {
        let same = Some(page.port).filter(|port| is_free(*port));
        let (number, doors) =
            same.into_iter().chain((0..TRIES).filter_map(|_| free())).find_map(|port| Some((port, take(port)?)))?;
        let (end, ended) = sofya_kernel::pair().ok()?;
        let there = page.there();
        thread::Builder::new().name("page".into()).spawn(move || serve(doors, &ended, &shared, &there)).ok()?;
        Some(Self { number, _end: end })
    }
}

/// Whether nobody here answers at this port of `localhost`, which is two addresses. It takes a look, since a Mac lets anybody have a port on
/// these who asks, though another program hears on every address, and gives them what was for that one.
fn is_free(port: u16) -> bool {
    let both = [IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    both.into_iter().all(|address| {
        let turn = sofya_kernel::alone();
        let came = TcpStream::connect_timeout(&(address, port).into(), MOMENT);
        drop(turn);
        came.is_err_and(|error| error.kind() != ErrorKind::TimedOut)
    })
}

/// One that the system gives. It's let go of, to be taken on both.
fn free() -> Option<u16> {
    let turn = sofya_kernel::alone();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()?.port();
    drop(turn); // by now nobody has it
    is_free(port).then_some(port)
}

/// Both addresses, or the only one on a machine that has no IPv6. None if another has either, or the system keeps it for itself.
fn take(port: u16) -> Option<Vec<TcpListener>> {
    // Or a program that starts meanwhile has the port too, and answers there after this let go of it.
    let _turn = sofya_kernel::alone();
    let mut doors = vec![TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?];
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Ok(other) => doors.push(other),
        Err(error) if [ErrorKind::AddrInUse, ErrorKind::PermissionDenied].contains(&error.kind()) => return None,
        Err(_) => {}
    }
    // Whoever knocked may have left by the time that it's let in.
    doors.iter().all(|door| door.set_nonblocking(true).is_ok()).then_some(doors)
}

/// Somebody who came in, and the end of an ssh that goes there.
struct Visit {
    browser: TcpStream,
    near: UnixStream,
}

impl Visit {
    fn end(&self) {
        // One at a time: on a Mac, of a browser that has said all that it had to, both at once do nothing.
        for how in [Shutdown::Write, Shutdown::Read] {
            let _ = self.browser.shutdown(how); // it fails when it's over already
            let _ = self.near.shutdown(how); // the same
        }
    }
}

/// Lets in whoever comes, until `ended` says that nobody has the port any more.
fn serve(doors: Vec<TcpListener>, ended: &UnixStream, shared: &Shared, there: &str) {
    let mut visits: Vec<Weak<Visit>> = vec![]; // the thread of each has it, and closes it
    loop {
        visits.retain(|visit| visit.strong_count() > 0);
        let is_full = visits.len() >= MOST;
        let mut waiting = vec![PollFd::new(ended, PollFlags::IN)];
        waiting.extend(doors.iter().filter(|_| !is_full).map(|door| PollFd::new(door, PollFlags::IN)));
        let again = Timespec::try_from(MOMENT).unwrap_or_default();
        if poll(&mut waiting, is_full.then_some(&again)).is_err() {
            continue; // a signal came
        }
        if waiting.first().is_some_and(|ended| !ended.revents().is_empty()) {
            drop(waiting);
            // First, so that whoever is sent out finds nobody at the door. A program that is only starting has a copy of it too.
            let turn = sofya_kernel::alone();
            drop(doors);
            drop(turn);
            return visits.iter().filter_map(Weak::upgrade).for_each(|visit| visit.end());
        }
        for door in doors.iter().filter(|_| !is_full) {
            let turn = sofya_kernel::alone();
            let came = door.accept(); // it never waits
            drop(turn);
            match came.and_then(|(browser, _)| let_in(browser, shared.ssh(&[], there))) {
                Ok(visit) => visits.push(visit),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => thread::sleep(MOMENT), // as with too many files open, and whoever it was is still at the door
            }
        }
    }
}

fn let_in(browser: TcpStream, mut ssh: Command) -> io::Result<Weak<Visit>> {
    browser.set_nonblocking(false)?; // on a Mac it's as the door is
    let _ = browser.set_nodelay(true); // or it's only slower
    let (near, far) = sofya_kernel::pair()?;
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::null());
    let child = sofya_kernel::start(&mut ssh)?;
    drop(ssh); // it has the other end, and nobody would notice when the child is gone
    let visit = Arc::new(Visit { browser, near });
    let its = Arc::downgrade(&visit);
    thread::Builder::new().name("visit".into()).spawn(move || carry(child, &visit))?;
    Ok(its)
}

/// Until both sides have said all that they had to, or one is gone.
fn carry(mut ssh: Child, visit: &Visit) {
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut &visit.browser, &mut &visit.near); // it fails when the other side is gone, which the other way tells
            let _ = visit.near.shutdown(Shutdown::Write);
        });
        let _ = io::copy(&mut &visit.near, &mut &visit.browser); // the same
        visit.end(); // a page is whole once it's said, and what its browser would add goes nowhere
    });
    let _ = ssh.kill(); // it may be over
    let _ = ssh.wait();
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        io::{Read as _, Write as _},
        os::unix::fs::PermissionsExt as _,
        process,
        time::Instant,
    };

    use super::*;

    #[test]
    fn a_page_of_the_machine_itself_is_told_from_any_other() {
        for (address, name, there, here) in [
            ("http://localhost:5173", "localhost:5173", "localhost:5173", "http://localhost:7"),
            (
                "http://localhost:5173/a?b=http://c.d/#e",
                "localhost:5173",
                "localhost:5173",
                "http://localhost:7/a?b=http://c.d/#e",
            ),
            ("http://LocalHost/", "localhost:80", "localhost:80", "http://localhost:7/"),
            ("https://127.0.0.1?a", "127.0.0.1:443", "127.0.0.1:443", "https://127.0.0.1:7?a"),
            ("http://[::1]:8000/a", "[::1]:8000", "[::1]:8000", "http://[::1]:7/a"),
            ("http://0.0.0.0:8000/", "0.0.0.0:8000", "127.0.0.1:8000", "http://localhost:7/"),
            ("http://[::]:8000/", "[::]:8000", "localhost:8000", "http://localhost:7/"),
            // All of these get a browser to this machine too.
            (r"http://localhost:80\@a.b/", "localhost:80", "localhost:80", r"http://localhost:7\@a.b/"),
            (r"http:///\localhost:80/", "localhost:80", "localhost:80", "http://localhost:7/"),
            ("http://a.b@localhost:80/", "localhost:80", "localhost:80", "http://a.b@localhost:7/"),
        ] {
            let page = Page::of(address).unwrap();
            assert_eq!((&*page.name(), &*page.there(), &*page.here(7)), (name, there, here), "{address}");
        }
        for address in [
            "http://localhost:80@a.b/",
            "http://localhost.a.b/",
            "http://a.localhost/",
            "http://localhostess:80/",
            "http://a.b/?http://localhost:80/",
            "http://localhost:0/",
            "http://localhost:65536/",
            "http://localhost:+80/",
            "http://localhost::80/",
            "http://localhost:80:a.b:80/",
            "http://127.0.0.10/",
            "http://192.168.0.1:5173/",
            "file://localhost/a",
            "mailto:a@localhost",
            "http://",
            "",
        ] {
            assert_eq!(Page::of(address), None, "{address}");
        }
    }

    /// A connection whose ssh is a script.
    struct Stand {
        folder: PathBuf,
        shared: Shared,
    }

    impl Stand {
        fn new(name: &str, script: &str) -> Self {
            let folder = env::temp_dir().join(format!("sofya-page-{name}-{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            let program = folder.join("ssh");
            let turn = sofya_kernel::alone();
            fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            drop(turn);
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let shared = Shared { program: program.into(), socket: folder.join("socket"), host: "studio".into() };
            Self { folder, shared }
        }
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder); // it's only untidy
        }
    }

    /// Says what it was asked for, and then what it hears.
    const ECHO: &str = "echo \"$*\"; exec cat";
    const HERE: [&str; 2] = ["127.0.0.1", "[::1]"];

    fn page(port: u16) -> Page {
        Page::of(&format!("http://localhost:{port}/a")).unwrap()
    }

    fn knock(here: &str, port: u16) -> io::Result<BufReader<TcpStream>> {
        // Or an ssh that starts meanwhile has a copy of it on a Mac, and it stays open after this let go of it.
        let turn = sofya_kernel::alone();
        let to = TcpStream::connect(format!("{here}:{port}"))?;
        drop(turn);
        to.set_read_timeout(Some(Duration::from_secs(10)))?;
        Ok(BufReader::new(to))
    }

    fn line(from: &mut BufReader<TcpStream>) -> String {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        line
    }

    /// The system gives ports in order, so another copy of the tests may have the next one before anybody looks.
    fn unused() -> u16 {
        (0..100).find_map(|_| free()).unwrap()
    }

    #[test]
    fn a_page_has_the_same_port_here_on_both_addresses_until_it_is_let_go_of() {
        let stand = Stand::new("same", ECHO);
        let there = page(unused());
        let port = Port::open(stand.shared.clone(), &there).unwrap();
        assert_eq!(port.number, there.port);
        let mut inside = HERE.map(|here| knock(here, port.number).unwrap());
        for visit in &mut inside {
            let asked = line(visit);
            assert!(asked.contains(&format!("-W localhost:{} ", there.port)), "{asked}");
            assert!(asked.starts_with("-F none ") && asked.contains("ProxyCommand=false"), "{asked}");
            visit.get_mut().write_all(b"hello\n").unwrap();
            assert_eq!(line(visit), "hello\n");
        }
        drop(port);
        for visit in &mut inside {
            assert_eq!(visit.read(&mut [0]).unwrap_or(0), 0, "whoever was in is out");
        }
        for here in HERE {
            // On a busy Mac somebody may still answer for an instant, and is gone. A program that got the door by accident would keep it
            // for as long as it runs.
            let end = Instant::now() + 10 * PATIENCE;
            while let Ok(mut came) = knock(here, there.port) {
                let mut said = String::new();
                let _ = came.read_line(&mut said); // it may be cut
                assert!(!said.contains("-W"), "nobody gets there any more: {said}");
                assert!(Instant::now() < end, "somebody keeps the door");
            }
        }
    }

    #[test]
    fn a_page_comes_whole_though_its_browser_has_said_all_that_it_had_to() {
        let stand = Stand::new("whole", "cat > /dev/null; seq 100000");
        let port = Port::open(stand.shared.clone(), &page(unused())).unwrap();
        let mut visit = knock(HERE[0], port.number).unwrap();
        visit.get_mut().write_all(b"a").unwrap();
        visit.get_mut().shutdown(Shutdown::Write).unwrap();
        let mut all = String::new();
        visit.read_to_string(&mut all).unwrap();
        assert_eq!((all.lines().count(), all.lines().last()), (100_000, Some("100000")));
    }

    #[test]
    fn a_port_that_something_here_has_is_left_to_it() {
        let stand = Stand::new("taken", ECHO);
        for address in ["127.0.0.1:0", "[::1]:0", "0.0.0.0:0", "[::]:0"] {
            let mine = TcpListener::bind(address).unwrap();
            let there = page(mine.local_addr().unwrap().port());
            let port = Port::open(stand.shared.clone(), &there).unwrap();
            assert_ne!(port.number, there.port, "{address}");
            assert!(line(&mut knock(HERE[0], port.number).unwrap()).contains(&format!("-W localhost:{} ", there.port)));
        }
    }

    #[test]
    fn whoever_comes_in_without_end_waits_at_the_door() {
        let stand = Stand::new("many", ECHO);
        let port = Port::open(stand.shared.clone(), &page(unused())).unwrap();
        let mut inside: Vec<_> = (0..MOST).map(|_| knock(HERE[0], port.number).unwrap()).collect();
        assert!(inside.iter_mut().all(|visit| line(visit).contains("-W")));
        let mut late = knock(HERE[0], port.number).unwrap();
        late.get_mut().set_read_timeout(Some(MOMENT * 3)).unwrap();
        assert!(late.read(&mut [0]).is_err(), "nobody lets it in");
        inside.pop();
        late.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        assert!(line(&mut late).contains("-W"), "there's room now");
    }

    #[test]
    fn a_page_that_nobody_serves_is_told_from_a_way_that_is_gone() {
        for (said, serves) in [
            ("debug1: mux_client_request_stdio_fwd: master session id: 3", Ok(true)),
            ("Stdio forwarding request failed: Session open refused by peer", Ok(false)),
            ("Connection closed by UNKNOWN port 65535", Err("the way there was cut".into())),
        ] {
            let stand = Stand::new("nobody", &format!("echo 'debug1: a' >&2; echo '{said}' >&2; exit 255"));
            // On a busy machine a script alone may take seconds to begin.
            assert_eq!(stand.shared.serves_within(20 * PATIENCE, &page(5173)), serves);
        }
    }

    #[test]
    fn a_machine_that_says_nothing_is_not_waited_for_long() {
        let stand = Stand::new("silent", "exec sleep 60");
        let began = Instant::now();
        assert_eq!(stand.shared.serves(&page(5173)), Ok(true), "the browser shows how that goes");
        assert!(began.elapsed() < 3 * PATIENCE);
    }
}
