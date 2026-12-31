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

/// A window keeps the server that it began with, which may be older than this program and has to be spoken to in its
/// own version.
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
    // This server doesn't say that the user looks back, and the key that ends it still may not reach the program.
    outer.say(b"q");
    outer.say(b"\x02\x1b[5~");
    outer.until("what was above", |outer| !outer.words().contains("typed"));
    outer.say(b"\x1b[5~q");
    outer.see("typed");
    outer.say(b"z\r");
    outer.until("the next key", |outer| outer.words().ends_with("and pasted z z"));
    outer.resize([50, 12]);
    outer.settle();
    outer.say(b"\x02?");
    outer.see("a new window");
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("an old one");
}

/// 20 kB each second, as on a bad mobile network.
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

/// The copies must not pile up in memory, and keys typed meanwhile still work.
#[test]
fn only_the_last_of_many_copies_waits_for_a_slow_link() {
    let home = Home::new("copies");
    let program = "text=$(head -c 30000 /dev/zero | tr '\\0' QQ); echo there; read -r x; i=0; \
                   while [ $i -lt 300 ]; do printf '\\033]52;c;%s\\007' $text; i=$((i+1)); done; \
                   printf '\\033]52;c;bGFzdA==\\007'; echo over; exec cat";
    home.open("a", &["/bin/sh", "-c", program]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    outer.pace = Some((100, Instant::now(), 0));
    let before = outer.log.len();
    outer.say(b"\r");
    outer.see("over");
    outer.until("the last one", |outer| outer.log.windows(15).any(|some| some == b"\x1b]52;c;bGFzdA=="));
    let took = outer.log.len() - before;
    assert!(took < 2_000_000, "{took} bytes, of 9 million that it copied");
}

/// However slow the link is, the last answer of the terminal is read here, and not by the shell that comes next.
#[test]
fn an_answer_that_comes_late_is_not_typed_in_the_shell() {
    let home = Home::new("late");
    home.open("a", &["/bin/sh", "-c", "echo there; exec cat"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    outer.settle();
    outer.is_deaf = true;
    outer.say(b"\x02d");
    let late = Instant::now() + Duration::from_millis(1500);
    outer.until("the time", |_| Instant::now() > late);
    outer.say(b"\x1b[?62;22c");
    assert_eq!(outer.end(), Some(0));
    outer.settle();
    assert!(!outer.text().contains("62;22"), "{}", outer.text());
    outer.check_clean("a late answer");
}

/// How many bytes it takes to show a key, for somebody who pays for each.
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

/// A simple random generator, so that each seed always gives the same noise.
fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    usize::try_from(*seed >> 33).unwrap()
}

/// Everything that programs may draw with, in any order.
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

/// The first byte that is neither text nor something that `draw.rs` writes, with what follows it.
fn strange(mut bytes: &[u8]) -> Option<String> {
    while let Some((first, rest)) = bytes.split_first() {
        let rest = match (first, rest) {
            (7 | 8 | b'\r' | b'\n' | b' '..=b'~' | 0x80.., _) => Some(rest),
            (0x1b, [b'[', rest @ ..]) => {
                let end = rest.iter().position(|byte| (0x40..0x7f).contains(byte)).unwrap_or(rest.len() - 1);
                let is_ours = match rest[end] {
                    b'h' | b'l' => ["?25", "?7", "?2026"].iter().any(|mode| rest[..end] == *mode.as_bytes()),
                    b'n' => rest[..end] == *b"5",
                    last => b"mHKMLrCDJq".contains(&last) && !rest[..end].contains(&b'?'),
                };
                is_ours.then(|| &rest[end + 1..])
            }
            (0x1b, [b']', rest @ ..]) => {
                let end = rest.windows(2).position(|some| some == b"\x1b\\").unwrap_or(rest.len());
                let is_ours =
                    ["2;", "8;", "12;rgb:", "112", "52;c;"].iter().any(|kind| rest.starts_with(kind.as_bytes()));
                (is_ours && !rest[..end].iter().any(u8::is_ascii_control))
                    .then(|| rest.get(end + 2..).unwrap_or_default())
            }
            _ => None,
        };
        let Some(rest) = rest else { return Some(bytes[..bytes.len().min(40)].escape_ascii().to_string()) };
        bytes = rest;
    }
    None
}

/// Random bytes, and beginnings of sequences that a terminal obeys.
#[test]
fn no_byte_of_a_program_is_an_order_to_the_terminal() {
    const ORDERS: [&[u8]; 14] = [
        b"\x1b]2;",
        b"\x1b]52;c;",
        b"\x1b]52;c;?",
        b"\x1b]8;;http://a\x1b\\",
        b"\x1b]12;",
        b"\x1b]7501;state=clear:id=sofya/come/12\x07",
        b"\x1bP$q",
        b"\x1b_G",
        b"\x1b[",
        b"\x1b[?",
        b"\x1b\\",
        b"\x07",
        "\u{9b}".as_bytes(),
        "\u{9d}52;c;".as_bytes(),
    ];
    let home = Home::new("bytes2");
    let mut seed = 0x0DD_B17E5;
    let mut all = vec![];
    for _ in 0..30_000 {
        match next(&mut seed) % 4 {
            0 => all.extend_from_slice(ORDERS[next(&mut seed) % ORDERS.len()]),
            _ => all.push(next(&mut seed).to_le_bytes()[0]),
        }
    }
    fs::write(home.folder.join("bytes"), all).unwrap();
    home.open(
        "a",
        &[
            "/bin/sh",
            "-c",
            "stty -echo; echo there; read -r x; cat bytes; printf '\\033c\\033\\\\\\033cover'; exec cat",
        ],
    );
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    let begun = outer.log.windows(8).rposition(|some| some == b"\x1b[?2031h").unwrap() + 8;
    outer.settle();
    outer.say(b"\r");
    outer.see("over");
    outer.settle();
    // Skips the request for the keyboard protocol, the last thing that is sent at the start.
    let begun = begun + outer.log[begun..].iter().position(|byte| *byte == b'u').map_or(0, |end| end + 1);
    let clusters = if outer.log[begun..].starts_with(b"\x1b[?2027h") { 8 } else { 0 };
    assert_eq!(strange(&outer.log[begun + clusters..]), None);
    for order in ["\x1bc", "a\x1b]0;b\x07", "\x1b[21t", "\x1b[?1049h", "\x1bPq\x1b\\", "\0"] {
        assert!(strange(order.as_bytes()).is_some(), "it would have seen {}", order.escape_debug());
    }
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("all of that");
}

/// What a program prints reaches the terminal only as something to look at.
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
