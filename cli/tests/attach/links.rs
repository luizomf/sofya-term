//! Slow links, terminals that say nothing, and programs that say anything.

use std::fmt::Write as _;

use super::*;

#[test]
fn a_terminal_that_answers_nothing_shows_it_all_the_same() {
    let home = Home::new("deaf");
    let pane = home.open("a", &["/bin/sh", "-c", "printf '\\033[31mred\\033[0m and plain\\n'; exec cat"]);
    let mut outer = home.type_with(&["attach", "-t", "a"], SIZE, |command| command.env("TERM", "vt100"));
    outer.is_deaf = true;
    outer.see("red and plain");
    outer.say(b"typed\r");
    outer.until("typed", |outer| outer.words().ends_with("typed typed"));
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("no answers");
    assert!(home.list.is_awake(pane));
}

/// A window keeps the server that it began with, and that may be older than this. One that says so is spoken to as such.
#[test]
fn a_server_of_the_first_version_shows_too() {
    let home = Home::new("old");
    let pane = home.open("a", &["/bin/sh", "-c", "seq 1 90; exec cat"]);
    let said = home.folder.join(format!("panes/{pane}.lock"));
    let process = fs::read_to_string(&said).unwrap().split_whitespace().next().unwrap().to_owned();
    fs::write(&said, format!("{process} 1 1\n")).unwrap();
    let mut outer = home.attach("a", SIZE);
    outer.see("90");
    outer.say(b"typed \x1b[200~and pasted\x1b[201~\r");
    outer.until("both", |outer| outer.words().ends_with("typed and pasted typed and pasted"));
    outer.say(b"\x02\x1b[5~");
    outer.until("what was above", |outer| !outer.words().contains("typed"));
    outer.say(b"\x1b[<65;5;5M".repeat(20).as_slice());
    outer.see("typed");
    outer.resize([50, 12]);
    outer.settle();
    outer.say(b"\x02?");
    outer.see("a new window");
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("an old one");
}

/// 20 kB each second, as a bad mobile network.
#[test]
fn control_c_in_a_flood_is_heard_soon_on_a_slow_link() {
    let home = Home::new("slow");
    home.open(
        "a",
        &[
            "/bin/sh",
            "-c",
            "trap 'echo; echo stopped; exec cat' INT; i=0; while :; do echo \"$i $i $i $i $i\"; i=$((i+1)); done",
        ],
    );
    let mut outer = home.attach("a", SIZE);
    outer.pace = Some((20, Instant::now(), 0));
    outer.until("some of it", |outer| outer.log.len() > 40_000);
    let pressed = Instant::now();
    outer.say(b"\x03");
    outer.see("stopped");
    assert!(pressed.elapsed() < Duration::from_secs(2), "{:?}", pressed.elapsed());
}

/// What it takes to show a key, for one who pays for each byte.
#[test]
fn a_key_takes_few_bytes() {
    let home = Home::new("bytes");
    home.open("a", &["/bin/sh", "-c", "echo there; exec cat"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    outer.say(b"abc");
    outer.see("abc");
    outer.settle();
    let before = outer.log.len();
    outer.say(b"d");
    outer.see("abcd");
    outer.settle();
    let took = outer.log[before..].escape_ascii().to_string();
    assert!(outer.log.len() - before < 30, "{took}");
}

/// The next number of a row that looks like chance, and is the same each time.
fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    usize::try_from(*seed >> 33).unwrap()
}

/// Anything that programs may draw with, in any order.
fn noise(seed: &mut u64) -> String {
    const PIECES: [&str; 24] = [
        "\x1b[m",
        "\x1b[1m",
        "\x1b[3;4m",
        "\x1b[7m",
        "\x1b[38;5;99m",
        "\x1b[48;2;9;80;70m",
        "\x1b[41m",
        "\x1b[K",
        "\x1b[1K",
        "\x1b[3L",
        "\x1b[2M",
        "\x1b[4P",
        "\x1b[5@",
        "\x1b[2S",
        "\x1b[T",
        "\r\n",
        "\n\n\n",
        "日本",
        "👋",
        "👨‍👩‍👧",
        "é",
        "e\u{301}",
        "❤️",
        "\t",
    ];
    let mut out = String::new();
    for _ in 0..60 {
        match next(seed) % 5 {
            0 => write!(out, "\x1b[{};{}H", next(seed) % 24 + 1, next(seed) % 80 + 1).unwrap(),
            1 | 2 => out += PIECES[next(seed) % PIECES.len()],
            3 => out += &"some words of it ".repeat(next(seed) % 7),
            _ => write!(out, "{}", next(seed)).unwrap(),
        }
    }
    out
}

#[test]
fn whatever_a_program_draws_is_there() {
    const TURNS: u32 = 40;
    let home = Home::new("noise");
    let mut seed = 0x5EED_0FA7_E57A_4B1D;
    for turn in 0..TURNS {
        fs::write(home.folder.join(turn.to_string()), noise(&mut seed)).unwrap();
    }
    let shows = "stty -echo; echo ready; read -r x; i=0; while cat $i 2>/dev/null; do echo $i > shown; read -r x; i=$((i+1)); done; exec cat";
    let pane = home.open("a", &["/bin/sh", "-c", shows]);
    let mut outer = home.attach("a", SIZE);
    outer.see("ready");
    outer.say(b"\r");
    for turn in 0..TURNS {
        home.wait_for("shown", |shown| shown.trim() == turn.to_string());
        home.compare(pane, &mut outer, &format!("noise {turn}"));
        outer.say(b"\r");
    }
}

/// Nothing that a program prints gets to the terminal but as something to see.
#[test]
fn what_a_program_says_to_the_terminal_stays_with_the_server() {
    let home = Home::new("hostile");
    let says = "printf '\\033]52;p;aGk=\\007\\033]0;a\\033]2;b\\007\\033[?1049h\\033c\\033[21t\\033]4;1;red\\007\\033P+q544e\\033\\\\'; \
                printf '\\033]8;;file:///etc/passwd\\033\\\\link\\033]8;;\\033\\\\ \\302\\233 \\342\\200\\256 done'; exec cat";
    home.open("a", &["/bin/sh", "-c", says]);
    let mut outer = home.attach("a", SIZE);
    outer.see("done");
    let begun = outer.log.windows(8).rposition(|some| some == b"\x1b[?2031h").unwrap();
    outer.say(b"\x1b[<35;2;1M");
    outer.settle();
    let log = String::from_utf8_lossy(&outer.log[begun..]).into_owned();
    for never in ["\x1bc", "\x1b[21t", "\x1b]4;", "544e", "file:", "\u{9b}", "\u{202e}", "\x1b]0;"] {
        assert!(!log.contains(never), "{}", log.escape_debug());
    }
    outer.say(b"\x02d");
    outer.end();
    outer.check_clean("all that");
}
