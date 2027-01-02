//! The rows that a window far away gets before it scrolls to them: see `ahead.rs` in the server.

use sofya_wire::{Rows, Stand};

use super::*;

/// Prints this many lines, and then one for each that is typed.
const PRINTS: [&str; 3] = [
    "/bin/sh",
    "-c",
    "i=0; while [ $i -lt 100 ]; do echo line $i; i=$((i + 1)); done; stty -echo; while read -r line; do echo \"$line\"; done",
];

struct Far {
    window: Window,
    stand: Stand,
    rows: Vec<Rows>,
}

impl Far {
    fn new(server: &Server) -> Self {
        let mut window = server.stranger();
        for request in [Request::Seen, Request::Ahead, attach()] {
            window.ask(&request);
        }
        Self { window, stand: Stand::default(), rows: vec![] }
    }

    /// Takes what comes until nothing does for a while, and says that it did.
    /// Waits for the screen to show this, however busy the machine is, with the server still there.
    fn until(&mut self, server: &mut Server, text: &str) {
        let end = Instant::now() + Duration::from_secs(90);
        loop {
            self.rest();
            if self.window.frame.text().contains(text) {
                return;
            }
            if let Some(status) = server.process.try_wait().unwrap() {
                panic!("the server ended, and its shell with it: {status}");
            }
            assert!(Instant::now() < end, "no {text}: {}", self.window.frame.text());
        }
    }

    fn rest(&mut self) {
        self.window.stream.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        loop {
            let reply = match self.window.inbox.take().unwrap() {
                Some(reply) => reply,
                None if self.window.inbox.fill(&mut self.window.stream).is_ok_and(|more| more) => continue,
                None => return,
            };
            match reply {
                Reply::Stands(stand) => self.stand = stand,
                Reply::Screen(screen) => {
                    self.window.frame.apply(*screen);
                    self.window.ask(&Request::Seen);
                }
                Reply::Rows(rows) => {
                    self.rows.push(*rows);
                    self.window.ask(&Request::Seen);
                }
                _ => {}
            }
        }
    }

    /// What it has for the row with this number, if that's still of use.
    fn text(&self, number: u64) -> Option<String> {
        let mut rows = self.rows.iter().rev().filter(|rows| rows.age == self.stand.age);
        let line = rows.find_map(|rows| rows.lines.get(usize::try_from(number.checked_sub(rows.first)?).ok()?))?;
        Some(line.cells.iter().map(|cell| &*cell.text).collect())
    }
}

#[test]
fn what_it_gets_is_what_it_sees_once_it_scrolls_there() {
    let server = Server::start("ahead", &PRINTS);
    let mut far = Far::new(&server);
    far.rest();
    assert_eq!((far.stand.top, far.stand.moves, far.stand.scrolls), (91, 0, true));
    assert_eq!(far.text(90).as_deref(), Some("line 90"));
    assert_eq!(far.rows.iter().map(|rows| rows.lines.len()).sum::<usize>(), 60, "six screens, each row once");
    far.window.point(1, 1, Act::Wheel(-7));
    far.window.ask(&Request::Scroll(Scroll::PageUp));
    far.rest();
    assert_eq!((far.stand.top, far.stand.moves), (74, 2), "both were answered");
    assert_eq!(far.window.frame.text().lines().next(), Some("line 74"));
    assert_eq!(far.text(74).as_deref(), Some("line 74"));
    far.window.type_in("more\n");
    far.rest();
    assert_eq!((far.stand.top, far.stand.moves), (92, 2));
    assert_eq!(far.text(91).as_deref(), Some("line 91"), "it has scrolled away since");
}

/// What `clear` does, and then lines that fill the screen one by one. The rows from before had the same places.
#[test]
fn what_was_erased_never_comes() {
    let server = Server::start(
        "ahead-clear",
        &["/bin/sh", "-c", "seq 15; stty -echo; while read -r line; do echo \"$line\"; done"],
    );
    let mut far = Far::new(&server);
    far.rest();
    assert_eq!(far.text(0).as_deref(), Some("1"));
    far.window.type_in("\x1b[H\x1b[2J\x1b[3J\n");
    far.rest();
    for line in 20..28 {
        far.window.type_in(&format!("{line}\n"));
        far.rest();
    }
    far.window.type_in("28\n29\n30\n31\n32\n"); // the first rows scroll away at once
    far.rest();
    let came: Vec<_> = (1..4).map(|row| far.text(row).unwrap()).collect();
    assert_eq!(came, ["20", "21", "22"]);
}

/// Each row comes with its colors.
#[test]
fn they_come_again_when_the_colors_change() {
    let server = Server::start("ahead-colors", &PRINTS);
    let mut far = Far::new(&server);
    far.rest();
    let before = far.stand.age;
    far.window.type_in("\x1b]4;1;#123456\x07red\n");
    far.rest();
    assert_ne!(far.stand.age, before);
    assert_eq!(far.text(91).as_deref(), Some("line 91"));
}

/// Or a window would scroll by itself through rows that wrap in another way.
#[test]
fn another_size_makes_all_of_them_useless() {
    let server = Server::start("ahead-size", &PRINTS);
    let mut far = Far::new(&server);
    far.rest();
    let before = far.stand.age;
    far.window.ask(&Request::Resize(Size { cols: 3, ..SIZE }));
    far.rest();
    assert_ne!(far.stand.age, before);
    assert!(far.rows.last().unwrap().lines.iter().all(|line| line.cells.len() == 3));
}

#[test]
fn a_window_that_didn_t_ask_hears_nothing_of_it() {
    let server = Server::start("ahead-not", &PRINTS);
    let mut window = server.window();
    window.see("line 99");
    window.point(1, 1, Act::Wheel(-7));
    window.stream.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    while window.inbox.fill(&mut window.stream).is_ok_and(|more| more) {}
    while let Some(reply) = window.inbox.take().unwrap() {
        assert!(!matches!(reply, Reply::Stands(_) | Reply::Rows(_)), "{reply:?}");
    }
}

/// A window at the top of all that the terminal keeps, while a program prints a line now and then: the oldest rows
/// are dropped, and with them those that the window had.
#[test]
fn the_shell_goes_on_when_rows_that_the_window_had_are_dropped() {
    let prints = sh(
        "seq 45000; read -r _; sleep 4; i=0; while [ $i -lt 100 ]; do echo $i; i=$((i + 1)); sleep 0.05; done;                      echo over; sleep 60",
    );
    let mut server = Server::start("ahead-top", &prints);
    let mut window = server.stranger();
    let size = Size { cols: 200, rows: 50, ..SIZE };
    for request in [Request::Seen, Request::Ahead, Request::Attach { size, colors: Box::new(colors()) }] {
        window.ask(&request);
    }
    let mut far = Far { window, stand: Stand::default(), rows: vec![] };
    far.until(&mut server, "45000");
    far.window.type_in("\n");
    far.rest(); // what is typed goes to the end, so the top comes after it
    far.window.ask(&Request::Scroll(Scroll::Top));
    far.rest();
    assert_eq!(far.window.frame.text().lines().next().map(str::len), Some(5), "the oldest of thirty thousand rows");
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(14) {
        thread::sleep(Duration::from_millis(50));
        if let Some(status) = server.process.try_wait().unwrap() {
            panic!("the server ended, and its shell with it: {status}");
        }
        far.rest(); // until it has printed them all
    }
    far.window.ask(&Request::Scroll(Scroll::Bottom));
    far.until(&mut server, "over");
}
