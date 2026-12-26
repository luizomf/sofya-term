//! The server as a window sees it: over its socket, one process to another.

use std::{
    env, fs,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use toyterm_wire::{Colors, Frame, Inbox, Place, Reply, Request, Size, VERSION, pack};

const SIZE: Size = Size { cols: 40, rows: 10, cell: [10, 20] };
const PATIENCE: Duration = Duration::from_secs(10);

/// A server of its own, in a directory of its own.
struct Server {
    process: Child,
    home: PathBuf,
    place: Place,
}

impl Server {
    fn start(name: &str, command: &[&str]) -> Self {
        // Short: a socket's path has at most 104 bytes.
        let home = PathBuf::from("/tmp").join(format!("toyterm-{name}-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let process = Command::new(env!("CARGO_BIN_EXE_toyterm-server"))
            .args(["--session", "test"])
            .args(command)
            .env("XDG_RUNTIME_DIR", &home)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let place = Place::inside(&home.join("toyterm"), "test").unwrap();
        Self { process, home, place }
    }

    fn knock(&self) -> UnixStream {
        let end = Instant::now() + PATIENCE;
        loop {
            match UnixStream::connect(&self.place.socket) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(PATIENCE)).unwrap();
                    return stream;
                }
                Err(error) => assert!(Instant::now() < end, "nobody answers: {error}"),
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn window(&self) -> Window {
        let mut window = Window { stream: self.knock(), inbox: Inbox::default(), frame: Frame::default() };
        window.ask(&attach(VERSION));
        window
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn attach(version: u32) -> Request {
    let colors = Colors { foreground: [1; 3], background: [2; 3], cursor: [3; 3], palette: [[4; 3]; 16] };
    Request::Attach { version, size: SIZE, colors: Box::new(colors) }
}

/// What a window is, without the pixels.
struct Window {
    stream: UnixStream,
    inbox: Inbox,
    frame: Frame,
}

impl Window {
    fn ask(&mut self, request: &Request) {
        let mut bytes = vec![];
        pack(request, &mut bytes).unwrap();
        std::io::Write::write_all(&mut self.stream, &bytes).unwrap();
    }

    fn type_in(&mut self, text: &str) {
        self.ask(&Request::Text(text.into()));
    }

    /// None when the server hung up.
    fn hear(&mut self) -> Option<Reply> {
        loop {
            if let Some(reply) = self.inbox.take().unwrap() {
                return Some(reply);
            }
            let more = self.inbox.fill(&mut self.stream);
            if !more.unwrap_or_else(|error| panic!("{error}, and the screen says:\n{}", self.frame.text())) {
                return None;
            }
        }
    }

    fn see(&mut self, wanted: &str) {
        self.wait(|screen| screen.contains(wanted), wanted);
    }

    fn wait(&mut self, done: impl Fn(&str) -> bool, wanted: &str) {
        let end = Instant::now() + PATIENCE;
        while !done(&self.frame.text()) {
            assert!(Instant::now() < end, "{wanted:?} never came; the screen says:\n{}", self.frame.text());
            match self.hear() {
                Some(Reply::Update(update)) => self.frame.apply(update),
                other => panic!("{wanted:?} never came, but {other:?}; the screen says:\n{}", self.frame.text()),
            }
        }
    }
}

const fn sh(script: &str) -> [&str; 3] {
    ["/bin/sh", "-c", script]
}

#[test]
fn a_program_outlives_the_window_and_the_next_one_finds_the_screen_as_it_was() {
    let server = Server::start("outlive", &["/bin/sh"]);
    let mut first = server.window();
    first.type_in("PS1='$ '; clear; echo \"Olá 👋\"\r");
    first.wait(|screen| screen.starts_with("Olá 👋\n$"), "the greeting, and a prompt after it");
    // It answers only if it's the same one, still there.
    first.type_in("n=0; while read -r word; do n=$((n+1)); echo \"$word number $n\"; done\r");
    first.type_in("line\r");
    first.see("line number 1");
    let before = first.frame.text();
    drop(first); // as when it's killed: the kernel closes the socket

    let mut second = server.window();
    second.wait(|screen| screen == before, "the same screen");
    second.type_in("line\r");
    second.see("line number 2");
}

#[test]
fn what_is_printed_with_no_window_is_there_later() {
    let server = Server::start("away", &sh("echo ready; read -r _; sleep 0.3; echo later; sleep 60"));
    let mut window = server.window();
    window.see("ready");
    window.type_in("\r");
    drop(window);
    thread::sleep(Duration::from_millis(600));
    server.window().see("later");
}

#[test]
fn only_the_user_can_reach_the_socket() {
    let server = Server::start("private", &sh("sleep 60"));
    drop(server.knock());
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&server.place.socket), 0o600);
    assert_eq!(mode(server.place.socket.parent().unwrap()), 0o700);
}

#[test]
fn a_second_server_leaves_the_first_alone() {
    let server = Server::start("twice", &sh("echo first; sleep 60"));
    let mut window = server.window();
    window.see("first");
    let second = Command::new(env!("CARGO_BIN_EXE_toyterm-server"))
        .args(["--session", "test", "/bin/echo", "second"])
        .env("XDG_RUNTIME_DIR", &server.home)
        .status()
        .unwrap();
    assert!(second.success());
    drop(window);
    server.window().see("first");
}

#[test]
fn a_new_window_takes_the_place_of_the_old_one() {
    let server = Server::start("takeover", &sh("echo hello; sleep 60"));
    let mut old = server.window();
    old.see("hello");
    server.window().see("hello");
    while old.hear().is_some() {}
}

#[test]
fn a_window_from_another_version_is_told_so() {
    let server = Server::start("version", &sh("echo hello; sleep 60"));
    let _window = server.window();
    let mut stranger = Window { stream: server.knock(), inbox: Inbox::default(), frame: Frame::default() };
    stranger.ask(&attach(VERSION + 1));
    assert!(matches!(stranger.hear(), Some(Reply::Refused(_))));
}

#[test]
fn the_server_leaves_with_the_shell() {
    let mut server = Server::start("leave", &sh("read -r _"));
    let mut window = server.window();
    window.type_in("\r");
    while window.hear().is_some() {}
    assert!(server.process.wait().unwrap().success());
    assert!(!server.place.socket.exists());
}

#[test]
fn the_program_starts_with_the_size_of_the_window() {
    let server = Server::start("size", &sh("stty size; sleep 60"));
    server.window().see("10 40");
}

#[test]
fn a_resize_reaches_the_program_and_the_screen() {
    let server = Server::start("resize", &sh("trap 'stty size' WINCH; echo ready; while :; do sleep 0.05; done"));
    let mut window = server.window();
    window.see("ready");
    window.ask(&Request::Resize(Size { cols: 30, rows: 6, ..SIZE }));
    window.see("6 30");
    assert_eq!((window.frame.cols, window.frame.cells.len()), (30, 180));
}

#[test]
fn a_program_that_asks_who_we_are_gets_an_answer() {
    let server = Server::start("who", &sh("stty raw -echo; printf '\\033[c'; head -c 5 | tr '\\033' E; sleep 60"));
    server.window().see("E[?62");
}

#[test]
fn more_typing_than_the_pty_holds_neither_blocks_nor_gets_lost() {
    let server =
        Server::start("typing", &sh("stty raw -echo; echo ready; sleep 0.3; head -c 200000 | wc -c; sleep 60"));
    let mut window = server.window();
    window.see("ready");
    window.type_in(&"x".repeat(200_000));
    window.see("200000");
}

#[test]
fn what_scrolled_away_is_still_there() {
    let server = Server::start("scroll", &sh("echo first; seq 5000; sleep 60"));
    let mut window = server.window();
    window.see("5000");
    window.ask(&Request::Scroll(-1_000_000));
    window.see("first");
}

#[test]
fn a_held_frame_waits_for_the_program_to_let_go() {
    let script =
        "printf 'before\\033[?2026h'; sleep 0.3; printf ' half'; sleep 0.3; printf ' whole\\033[?2026l'; sleep 60";
    let server = Server::start("held", &sh(script));
    let mut window = server.window();
    window.wait(|screen| !screen.is_empty(), "anything");
    let first = window.frame.text();
    assert!(first == "before" || first == "before half whole", "a half-drawn screen: {first}");
    window.see("before half whole");
}
