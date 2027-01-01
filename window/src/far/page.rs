//! Opens a page that a program on another machine serves only to that machine, such as `http://localhost:5173`. A port
//! of this machine leads there, by the connection that the tabs of that machine use: each time the browser connects, an
//! ssh takes that to the port there.
//!
//! ssh can do this by itself (`ssh -O forward`), but such a port belongs to the connection, which outlives the tab and
//! even Sofya while the browser has a page open. This one is gone with Sofya, however that ends.
//!
//! A link may be written by anybody, and it can't reach anything here with this: an address of that machine never opens
//! as one of this machine, and a port that some program here has stays with that program.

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

/// The names of a machine for itself, each with how to reach it there, and what to call it here. A program that prints
/// the fourth or the last one listens on all addresses of its machine.
const ITSELF: [[&str; 3]; 5] = [
    ["localhost", "localhost", "localhost"],
    ["127.0.0.1", "127.0.0.1", "127.0.0.1"],
    ["[::1]", "[::1]", "[::1]"],
    ["0.0.0.0", "127.0.0.1", "localhost"],
    ["[::]", "localhost", "localhost"],
];
/// What ssh says with `-v` once a program there accepted the connection. Nothing else in its output tells.
const TAKEN: &str = "master session id";
/// What it says when none did.
const REFUSED: &str = "refused by peer";
/// How long to wait for one of the two. After that the browser finds out by itself.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long a program here may take to answer at a port. On the same machine it's immediate, unless the program hangs.
const MOMENT: Duration = Duration::from_millis(200);
/// How many free ports to try, since another program may take one first.
const TRIES: usize = 3;
/// The most connections at once for one port. A browser has some six for a page. An app may only have 256 files open,
/// and the shells need some of them.
const MOST: usize = 24;

/// The address of a page that a machine serves to itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Up to the host.
    before: String,
    itself: [&'static str; 3],
    port: u16,
    /// Everything after the port.
    rest: String,
}

impl Page {
    /// None if the address is of another host.
    pub fn of(address: &str) -> Option<Self> {
        let schemes = [("http://", 80), ("https://", 443)];
        let (scheme, usual) = schemes.into_iter().find(|(scheme, _)| address.starts_with(scheme))?;
        // As a browser reads it: a \ is a /, and there may be any number of them before the host.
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

    pub fn name(&self) -> String {
        format!("{}:{}", self.itself[0], self.port)
    }

    /// Its host and port there, as ssh wants them.
    pub fn there(&self) -> String {
        format!("{}:{}", self.itself[1], self.port)
    }

    pub fn here(&self, port: u16) -> String {
        format!("{}{}:{port}{}", self.before, self.itself[2], self.rest)
    }
}

#[derive(Clone, Debug)]
pub struct Shared {
    program: OsString,
    pub socket: PathBuf,
    /// Shows in the list of processes.
    pub host: String,
}

impl Shared {
    pub fn new(socket: PathBuf, host: String) -> Self {
        Self { program: "ssh".into(), socket, host }
    }

    /// An ssh that connects its input and output to this place there. It ignores the settings of its user, and if the
    /// connection is gone it fails instead of making another.
    fn ssh(&self, more: &[&str], there: &str) -> Command {
        let mut path = OsString::from("ControlPath=");
        path.push(&self.socket);
        let mut ssh = Command::new(&self.program);
        ssh.args(["-F", "none", "-o", "ProxyCommand=false", "-o"]).arg(path).args(more);
        ssh.args(["-W", there, "--", &self.host]);
        ssh
    }

    /// Whether a program there answers at the host and port of this page. An error if the connection is gone.
    pub fn serves(&self, page: &Page) -> Result<bool, String> {
        self.serves_within(PATIENCE, page)
    }

    fn serves_within(&self, patience: Duration, page: &Page) -> Result<bool, String> {
        let mut ssh = self.ssh(&["-v"], &page.there());
        // Its input stays open, since the program there may leave at the end of it.
        ssh.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut ssh = sofya_kernel::start(&mut ssh).map_err(|error| format!("ssh: {error}"))?;
        let errors = ssh.stderr.take().ok_or("ssh says nothing")?;
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            let mut last = String::new();
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                if line.contains(TAKEN) {
                    return drop(tell.send(Ok(true))); // if it's late, nobody waits any more
                }
                last = line;
            }
            let is_refused = last.contains(REFUSED);
            let _ = tell.send(if is_refused { Ok(false) } else { Err("the way there was cut".into()) });
        });
        let said = told.recv_timeout(patience).unwrap_or(Ok(true));
        let _ = ssh.kill(); // it may be over
        let _ = ssh.wait();
        said
    }
}

/// A port of this machine that leads to a page of another, on both addresses of `localhost`. Dropping it closes the
/// port and all of its connections.
pub struct Port {
    pub number: u16,
    /// The thread ends when this is dropped.
    _end: UnixStream,
}

impl Port {
    /// Uses the same port number as there if it can, since some pages have their own address in them. None if no port
    /// is free.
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

/// Whether nothing on this machine answers at this port of `localhost`, on either address. Opening it isn't enough to
/// know: a Mac allows that even if another program listens on all addresses, and this would take what is meant for that
/// program.
fn is_free(port: u16) -> bool {
    let both = [IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    both.into_iter().all(|address| {
        let turn = sofya_kernel::alone();
        let came = TcpStream::connect_timeout(&(address, port).into(), MOMENT);
        drop(turn);
        came.is_err_and(|error| error.kind() != ErrorKind::TimedOut)
    })
}

/// A port that the system chose. It's closed again, to be opened on both addresses.
fn free() -> Option<u16> {
    let turn = sofya_kernel::alone();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()?.port();
    drop(turn); // it's closed by now
    is_free(port).then_some(port)
}

/// Opens both addresses, or the only one if the machine has no IPv6. None if either is in use, or reserved by the
/// system.
fn take(port: u16) -> Option<Vec<TcpListener>> {
    // Or a program that starts meanwhile would inherit the port, and keep it open after this closes it.
    let _turn = sofya_kernel::alone();
    let mut doors = vec![TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?];
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Ok(other) => doors.push(other),
        Err(error) if [ErrorKind::AddrInUse, ErrorKind::PermissionDenied].contains(&error.kind()) => return None,
        Err(_) => {}
    }
    // Somebody who connected may be gone before `accept`.
    doors.iter().all(|door| door.set_nonblocking(true).is_ok()).then_some(doors)
}

/// A connection from the browser, and one end of the ssh that carries it.
struct Visit {
    browser: TcpStream,
    near: UnixStream,
}

impl Visit {
    fn end(&self) {
        // One at a time: on a Mac, closing both at once does nothing if the browser has already closed its side.
        for how in [Shutdown::Write, Shutdown::Read] {
            let _ = self.browser.shutdown(how); // it fails when it's over already
            let _ = self.near.shutdown(how);
        }
    }
}

/// Accepts connections until `ended` tells that the port was dropped.
fn serve(doors: Vec<TcpListener>, ended: &UnixStream, shared: &Shared, there: &str) {
    let mut visits: Vec<Weak<Visit>> = vec![]; // the thread of each one owns it, and closes it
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
            // Close the port first, so that whoever is disconnected finds nobody there. A program that is just starting
            // has a copy of it too.
            let turn = sofya_kernel::alone();
            drop(doors);
            drop(turn);
            return visits.iter().filter_map(Weak::upgrade).for_each(|visit| visit.end());
        }
        for door in doors.iter().filter(|_| !is_full) {
            let room = sofya_kernel::room();
            let turn = sofya_kernel::alone();
            let came = room.and_then(|()| door.accept()); // it never blocks
            drop(turn);
            match came.and_then(|(browser, _)| let_in(browser, shared.ssh(&[], there))) {
                Ok(visit) => visits.push(visit),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => thread::sleep(MOMENT), // such as too many open files, and the connection still waits
            }
        }
    }
}

fn let_in(browser: TcpStream, mut ssh: Command) -> io::Result<Weak<Visit>> {
    browser.set_nonblocking(false)?; // on a Mac it inherits this from the listener
    let _ = browser.set_nodelay(true); // if this fails, it's only slower
    let (near, far) = sofya_kernel::pair()?;
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::null());
    let child = sofya_kernel::start(&mut ssh)?;
    drop(ssh); // it has a copy of the other end, and would hide that the child is gone
    let visit = Arc::new(Visit { browser, near });
    let its = Arc::downgrade(&visit);
    thread::Builder::new().name("visit".into()).spawn(move || carry(child, &visit))?;
    Ok(its)
}

/// Copies in both directions until both sides are done, or one is gone.
fn carry(mut ssh: Child, visit: &Visit) {
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut &visit.browser, &mut &visit.near); // an error means that the other side is gone, and the other direction notices too
            let _ = visit.near.shutdown(Shutdown::Write);
        });
        let _ = io::copy(&mut &visit.near, &mut &visit.browser);
        visit.end(); // the page is complete, and nothing that the browser may add matters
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
            // A browser would take all of these for this machine too.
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
            let _ = fs::remove_dir_all(&self.folder); // it would only be untidy
        }
    }

    /// Prints its arguments, and then its input.
    const ECHO: &str = "echo \"$*\"; exec cat";
    const HERE: [&str; 2] = ["127.0.0.1", "[::1]"];

    fn page(port: u16) -> Page {
        Page::of(&format!("http://localhost:{port}/a")).unwrap()
    }

    fn knock(here: &str, port: u16) -> io::Result<BufReader<TcpStream>> {
        // On a Mac, an ssh that starts meanwhile would inherit it and keep it open.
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

    /// The system gives ports in order, so another run of the tests may get the next one first.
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
            // On a busy Mac somebody may still answer for an instant. A program that inherited the port would keep it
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
            // On a busy machine, a script may take seconds just to start.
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
