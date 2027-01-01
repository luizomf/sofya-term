//! A tab of another machine on a slow link.

use super::{
    super::{
        split::{LEFT, RIGHT},
        splitting::SPLIT,
    },
    *,
};

/// How much a screen may have when it scrolls. A network lets some ten packets through at once after a pause, and each
/// further part takes a round trip more.
const AT_ONCE: u64 = 14_000;
/// How long everything takes to get to the other side.
const WAY: Duration = Duration::from_secs(2);
const LINES: u32 = 256;

/// What only this line has. The app asks the system for such a character when it first shows it.
const fn mark(line: u32) -> char {
    char::from_u32(0x4e00 + line).unwrap()
}

impl App {
    /// A tab there where these lines were printed, and nothing goes on any more. Returns how many lines it shows.
    fn open_marked(&mut self, way: &Way) -> u32 {
        self.go(false, "bash", "bash");
        self.print_lines(way)
    }

    fn print_lines(&mut self, way: &Way) -> u32 {
        let size = self.heard("bash", "stty size");
        self.say(&format!(
            "text awk 'BEGIN {{ for (i = 0; i < {LINES}; i++) printf \"%c%c%c some line that scrolls away\\n\", 228, 184 + int(i / 64), 128 + i % 64 }}' | cat; echo over > ~/heard"
        ));
        until("it printed", || on("bash", "cat heard 2>&1") == "over", || on("bash", "cat heard 2>&1"));
        way.rest();
        size.split_whitespace().next().unwrap().parse().unwrap()
    }

    fn has_shown(&self, line: u32) -> bool {
        fs::read_to_string(self.folder.join("labels")).unwrap_or_default().contains(mark(line))
    }
}

/// Without the compression it was 119 kB for a large window.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_screen_that_scrolls_fits_in_what_a_network_sends_at_once() {
    let (mut app, way) = open("m-little");
    app.hear_labels();
    app.open_marked(&way);
    way.delay(WAY);
    let before = way.carried();
    app.press("115 \u{f729}", "command"); // to the beginning
    until("something comes", || way.carried() > before + 500, || way.carried().to_string());
    thread::sleep(WAY / 4);
    let bytes = way.carried() - before;
    println!("the first screen: {bytes} bytes");
    assert!(bytes < AT_ONCE, "{bytes}");
    until("it's the beginning", || app.has_shown(0), || app.shows());
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn it_scrolls_before_the_other_machine_hears_of_it() {
    let (mut app, way) = open("m-ahead");
    app.hear_labels();
    let rows = app.open_marked(&way);
    let top = LINES + 1 - rows; // the last row is the prompt's
    assert!(app.has_shown(top) && !app.has_shown(top - 1), "line {top} is the first one");
    way.delay(WAY);
    let began = Instant::now();
    app.say("wheel 300 300 1");
    until("the lines above", || app.has_shown(top - 3), || app.shows());
    let took = began.elapsed();
    println!("three lines further up after {took:.0?}");
    assert!(took < WAY, "{took:?}");
}

/// The mouse scrolls what is under it, and the keyboard stays in the other one.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_shell_beside_the_one_with_the_keyboard_scrolls_as_soon() {
    let (mut app, way) = open("m-ahead-beside");
    app.hear_labels();
    app.go(false, "bash", "bash");
    let left = app.heard("bash", "echo $SOFYA_PANE");
    let shown = app.shown();
    app.press(SPLIT.0, SPLIT.1);
    until("another beside it", || app.shown() != shown, || app.shows());
    let right = app.heard("bash", "echo $SOFYA_PANE");
    assert_ne!(left, right);
    app.say(&format!("prefix {LEFT}"));
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), left);
    let top = LINES + 1 - app.print_lines(&way);
    assert!(app.has_shown(top) && !app.has_shown(top - 1), "line {top} is the first one");
    app.say(&format!("prefix {RIGHT}"));
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), right);
    way.rest();
    way.delay(WAY);
    let began = Instant::now();
    app.say("wheel 200 300 1");
    until("the lines above", || app.has_shown(top - 3), || app.shows());
    let took = began.elapsed();
    assert!(took < WAY, "{took:?}");
    way.delay(Duration::ZERO);
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), right);
}
