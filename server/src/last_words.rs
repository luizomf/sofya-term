//! What a program with the whole screen said just before it ended, as an ssh does of a link that was cut, told from the picture that
//! was there. Both come by the same way, and nothing says which is which. But a picture is drawn: each part of it goes to its place,
//! and what is only said goes on from wherever the cursor was, in one piece of its own. And a program that goes on after it said
//! something had more to say than that.
//!
//! After them come those of whoever has the terminal next, and these are kept with the marks that a prompt has around it, which no
//! screen can give back.

use std::mem;

/// As much of it as is kept, in bytes: far more than any last words, and enough for some commands at a prompt that came before
/// anybody could tell that the program was over.
const MOST: usize = 64 * 1024;
/// How a shell begins to say where its prompt is, and where a command ends.
const MARK: &[u8] = b"\x1b]133;";
/// What takes the whole screen.
const WAYS_IN: [&[u8]; 3] = [b"\x1b[?1049h", b"\x1b[?1047h", b"\x1b[?47h"];
/// It asks for what's pasted in one piece. Without it each line of that would run.
const PASTES: &[u8] = b"\x1b[?2004h";

/// What came since the program began, or since it last went on for a while after it said something.
#[derive(Debug, Default)]
pub struct LastWords {
    bytes: Vec<u8>,
    /// Where something came after all before it was read, and so where somebody began to write.
    starts: Vec<usize>,
    /// The last of these that came after nothing had for a while.
    rested: usize,
    /// Up to here the program was still there.
    own: usize,
}

/// What goes to the screen of the shell.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// The last words of the program: text and its colors.
    pub reason: Vec<u8>,
    /// What came after it. All of it is as it came from the first mark of a shell on, and so is the rest if the program drew nothing
    /// there.
    pub rest: Vec<u8>,
}

impl LastWords {
    /// `starts` is whether there was nothing more to read before this, and `is_still` whether that was so for a while.
    pub fn add(&mut self, bytes: &[u8], starts: bool, is_still: bool) {
        if self.bytes.len() > 2 * MOST {
            self.shorten();
        }
        let end = self.bytes.len();
        if starts {
            self.starts.push(end);
        }
        if is_still {
            self.rested = end;
        }
        self.bytes.extend_from_slice(bytes);
    }

    /// The program is still there, so all this is from it.
    pub const fn own(&mut self) {
        self.own = self.bytes.len();
    }

    /// Whether somebody took the whole screen after the program was last there.
    pub fn is_taken_again(&self) -> bool {
        enters(self.bytes.get(self.own..).unwrap_or_default()).is_some()
    }

    /// From the beginning of a line, or what's left could begin in the middle of a sequence.
    fn shorten(&mut self) {
        let from = self.bytes.len() - MOST;
        let line = self.bytes.iter().skip(from).position(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        self.forget(from + line);
    }

    fn forget(&mut self, count: usize) {
        self.bytes.drain(..count);
        [self.own, self.rested] = [self.own, self.rested].map(|at| at.saturating_sub(count));
        self.starts = self.starts.iter().filter_map(|start| start.checked_sub(count)).collect();
    }

    /// Takes it all, with at most so many lines of the program's.
    pub fn take(&mut self, lines: usize) -> Left {
        let mut words = mem::take(self);
        if let Some(at) = enters(words.bytes.get(words.own..).unwrap_or_default()) {
            words.forget(words.own + at);
        }
        let Self { bytes, starts, rested, own } = words;
        let own = end_of_string(&bytes, own);
        let (own, after) = bytes.split_at_checked(own).unwrap_or_default();
        let later: Vec<_> = starts.iter().filter_map(|start| start.checked_sub(own.len())).collect();
        // Between the program and the first mark of a shell may be the last that the program drew.
        let mark = position(after, MARK);
        let (between, shell) = after.split_at_checked(mark.unwrap_or(after.len())).unwrap_or_default();
        let drawn = last_drawn(between, false);
        // Lines that came by themselves are no end of a sequence that was cut before them, as a link that closes may leave one.
        let plain_from = own.iter().rposition(|byte| *byte == 0x1b).map_or(0, |at| at + 1);
        let line =
            starts.iter().copied().find(|start| *start >= plain_from && own.ends_with(b"\n")).unwrap_or(own.len());
        let picture = own.get(..line).unwrap_or_default();
        let said = own.get(said_from(own, &starts, last_drawn(picture, true))..).unwrap_or_default();
        // One that went on to draw had said nothing. But a prompt may draw too, and a line that came by itself is worth more.
        // Words with no end of a line are of the picture if they came right after the rest of it.
        let begins = own.len() - said.len();
        let is_line = said.ends_with(b"\n") && starts.contains(&begins);
        let is_said = said.contains(&b'\n') || rested >= begins;
        let reason = if is_said && (drawn == 0 || is_line) { last_lines(&plain(said), lines).to_vec() } else { vec![] };
        let from = match said_from(between, &later, drawn) {
            _ if drawn == 0 => 0,
            // It may be the prompt.
            from if from == after.len() => drawn,
            from => from,
        };
        let between = between.get(from..).unwrap_or_default();
        // What a program asks for as it draws, such as the mouse, ends with it.
        let between = if drawn == 0 { between.to_vec() } else { to_show_again(between) };
        Left { reason, rest: [&between, shell].concat() }
    }
}

/// Where the words begin that follow the last thing that was drawn, which ends at `drawn`. What was drawn there may be a word too.
fn said_from(bytes: &[u8], starts: &[usize], drawn: usize) -> usize {
    if starts.contains(&drawn) {
        return drawn;
    }
    let start = starts.iter().copied().find(|start| *start > drawn && *start < bytes.len());
    let end = start.unwrap_or(bytes.len());
    // A line that ended may be a reason that was read together with the last of the picture.
    if bytes.get(drawn..end).is_some_and(|text| text.contains(&b'\n')) { drawn } else { end }
}

/// Where the program's part ends, if that's in the middle of a string, as of an image: what's left of that is no text.
fn end_of_string(bytes: &[u8], own: usize) -> usize {
    let mut end = 0;
    for piece in Pieces(bytes) {
        let is_cut = (end + 1..end + piece.bytes.len()).contains(&own);
        end += piece.bytes.len();
        if is_cut && matches!(piece.bytes, [0x1b, b']' | b'P' | b'_' | b'^' | b'X', ..]) {
            return end;
        }
        if end >= own {
            break;
        }
    }
    own
}

/// Just after the last thing in it that goes to a place of its own. If it isn't all from the program, what a prompt does to its own
/// line doesn't count, unless it goes up, where the shell has what was there before.
fn last_drawn(bytes: &[u8], is_own: bool) -> usize {
    let mut drawn = 0;
    let mut at = 0;
    for piece in Pieces(bytes) {
        at += piece.bytes.len();
        if piece.kind == Kind::Place || piece.kind == Kind::Near && (is_own || piece.bytes.ends_with(b"A")) {
            drawn = at;
        }
    }
    drawn
}

fn only(bytes: &[u8], is_wanted: impl Fn(&Piece<'_>) -> bool) -> Vec<u8> {
    Pieces(bytes).filter(is_wanted).flat_map(|piece| piece.bytes).copied().collect()
}

/// What of this goes to another screen than the one where it was shown: the text, what a prompt does around its cursor, and what it
/// says of itself. All else was done then, as a bell, or was for the program that had the screen, as the mouse.
pub fn to_show_again(bytes: &[u8]) -> Vec<u8> {
    only(bytes, |piece| match piece.kind {
        Kind::Text | Kind::Color | Kind::Near => true,
        Kind::Place => false,
        Kind::Other => piece.bytes.starts_with(MARK) || piece.bytes == PASTES,
    })
}

/// Only the text and its colors.
fn plain(bytes: &[u8]) -> Vec<u8> {
    let mut plain = at_the_left(&only(bytes, |piece| [Kind::Text, Kind::Color].contains(&piece.kind)));
    let begin = plain.iter().position(|byte| !b"\r\n".contains(byte)).unwrap_or(plain.len());
    plain.split_off(begin)
}

/// The same, with each line at the left up to where `ends_at_the_left` says. Some programs have the terminal go on right below
/// where the last line ended, and one that is killed leaves it so: a shell undoes that, but first it says what happened to the
/// program.
pub fn at_the_left(bytes: &[u8]) -> Vec<u8> {
    let end = ends_at_the_left(bytes).unwrap_or(bytes.len());
    let (before, rest) = bytes.split_at_checked(end).unwrap_or((bytes, &[]));
    let mut lines = vec![];
    for byte in before {
        if *byte == b'\n' && lines.last() != Some(&b'\r') {
            lines.push(b'\r');
        }
        lines.push(*byte);
    }
    lines.extend_from_slice(rest);
    lines
}

/// Where the first prompt is, or the next program that takes the whole screen: from there on a line goes where it says.
pub fn ends_at_the_left(bytes: &[u8]) -> Option<usize> {
    [&[MARK], &WAYS_IN[..]].concat().into_iter().filter_map(|end| position(bytes, end)).min()
}

fn last_lines(text: &[u8], count: usize) -> &[u8] {
    let body = text.strip_suffix(b"\n").unwrap_or(text);
    let ends = body.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n');
    let from = ends.map(|(at, _)| at + 1).nth(count.saturating_sub(1)).unwrap_or(0);
    text.get(from..).unwrap_or_default()
}

/// Just after the last thing in it that takes the whole screen.
fn enters(bytes: &[u8]) -> Option<usize> {
    WAYS_IN.iter().filter_map(|way| Some(bytes.windows(way.len()).rposition(|part| part == *way)? + way.len())).max()
}

fn position(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|part| part == wanted)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Color,
    /// It goes to some place of the screen, or to one that was saved, or changes what's there.
    Place,
    /// The same, not far from the cursor: a prompt may do it too.
    Near,
    /// Nothing that shows.
    Other,
}

#[derive(Debug)]
struct Piece<'b> {
    kind: Kind,
    bytes: &'b [u8],
}

/// The text and the sequences, one by one. One that something cuts ends there.
struct Pieces<'b>(&'b [u8]);

impl<'b> Iterator for Pieces<'b> {
    type Item = Piece<'b>;

    fn next(&mut self) -> Option<Piece<'b>> {
        let (kind, length) = match self.0 {
            [] => return None,
            [0x1b, b'[', rest @ ..] => {
                let inside = rest.iter().take_while(|byte| (0x20..=0x3f).contains(*byte)).count();
                match rest.split_at(inside) {
                    (inside, [end @ 0x40..=0x7e, ..]) => (kind(inside, *end), 3 + inside.len()),
                    _ => (Kind::Other, 2 + inside),
                }
            }
            [0x1b, b']' | b'P' | b'_' | b'^' | b'X', rest @ ..] => {
                let inside = rest.iter().take_while(|byte| **byte >= b' ').count();
                let end = match rest.get(inside..) {
                    Some([0x1b, b'\\', ..]) => 2,
                    Some([0x07, ..]) => 1,
                    _ => 0,
                };
                (Kind::Other, 2 + inside + end)
            }
            [0x1b, b'D' | b'E' | b'M' | b'c' | b'7' | b'8', ..] => (Kind::Place, 2),
            [0x1b, b' '..=b'/', _, ..] => (Kind::Other, 3), // which letters it has
            [0x1b, 0x1b, ..] | [0x1b] => (Kind::Other, 1),
            [0x1b, _, ..] => (Kind::Other, 2),
            bytes => match bytes.iter().take_while(|byte| is_text(**byte)).count() {
                0 => (Kind::Other, 1),
                length => (Kind::Text, length),
            },
        };
        let (bytes, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(Piece { kind, bytes })
    }
}

const fn is_text(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r' | 0x08 | b' '..)
}

/// Of a sequence with parameters, by what's inside and the letter that ends it.
fn kind(inside: &[u8], end: u8) -> Kind {
    match inside {
        [b'<'..=b'?', ..] | [.., b' '..=b'/'] => Kind::Other,
        _ if end == b'm' => Kind::Color,
        [b'2' | b'3', ..] if end == b'J' => Kind::Place, // all of the screen, and not what's below
        _ if b"@EFHILMPSTXZ`abdefrsu".contains(&end) => Kind::Place,
        _ if b"ABCDGJK".contains(&end) => Kind::Near,
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an ssh said at the end, and the last that a tmux, a vim and a less at its other side drew.
    const REASON: &str = "Connection to host closed by remote host.\r\nConnection to host closed.\r\n";
    const PICTURES: [&str; 4] = [
        "\x1b[1;23r\x1b[23;1H\n\x1b[Aflowing text\r\n\x1b[K\x1b[1;24r\x1b[23;1H",
        "\x1b[42m\x1b[39Xhost 12:12\x1b(B\x1b[m\x1b[?12l\x1b[?25h\x1b[5;17H\x1b[?1006l\x1b[?1006h\x1b[?1000h\x1b[?1002h",
        "\x1b[?25l\x1b[24;63H7\x1b[7;1H\x1b[?25h",
        "\r\x1b[Ka line of the file 47\r\n:\x1b[K",
    ];
    const PROMPT: &str = "\x1b[1m\x1b[7m%\x1b[27m\x1b[1m\x1b[0m   \r \r\x1b]133;D;137\x07\x1b]133;A;redraw=1\x07\r\x1b[0m\x1b[J$ \x1b[K\x1b[?2004h";

    /// Each of these begins after all before it was read. The program was there after `own` of them.
    fn left(pieces: &[&str], own: usize, is_still: bool) -> [String; 2] {
        let mut words = LastWords::default();
        for (index, piece) in pieces.iter().enumerate() {
            words.add(piece.as_bytes(), true, is_still);
            if index < own {
                words.own();
            }
        }
        let Left { reason, rest } = words.take(10);
        [reason, rest].map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn a_reason_is_told_from_the_picture_before_it() {
        for picture in PICTURES {
            for is_still in [false, true] {
                assert_eq!(left(&[picture, REASON, PROMPT], 2, is_still), [REASON, PROMPT], "{picture:?}");
                assert_eq!(left(&[picture, PROMPT], 1, is_still), ["", PROMPT], "{picture:?}");
                let together = format!("{picture}{REASON}");
                assert_eq!(left(&[&together, PROMPT], 1, is_still), [REASON, PROMPT], "read in one go");
                let cut = format!("{picture}\x1b[");
                assert_eq!(left(&[&cut, REASON, PROMPT], 2, is_still), [REASON, PROMPT], "after half a sequence");
            }
        }
    }

    /// A link may be cut as a tmux far away draws, and all of it is read together.
    #[test]
    fn what_a_program_asked_for_ends_with_it() {
        let asks = "\x1b[5;17H\x1b[?1006h\x1b[?1000h\x1b[?1002h\x1b]0;far\x07\x1b[>1u";
        for pieces in [vec![asks, REASON, PROMPT], vec![&[asks, REASON, PROMPT].concat()]] {
            let pieces = [vec!["\x1b[H"], pieces].concat();
            assert_eq!(left(&pieces, 1, false), [String::new(), format!("{REASON}{PROMPT}")]);
        }
    }

    #[test]
    fn what_shows_again_does_nothing_else() {
        let done = "\x07\x1b[?1000h\x1b[?25l\x1b[?2026h\x1b[>1u\x1b(0\x1b]0;a\x07\x1b]52;c;QQ==\x07\x1b[6n\x1b[c\x1b_Ga=T;QQ==\x1b\\\x1b[H\x1b[3J\x1bc";
        assert_eq!(to_show_again(format!("one{done}two{done}").as_bytes()), b"onetwo");
        assert_eq!(to_show_again(PROMPT.as_bytes()), PROMPT.as_bytes());
    }

    /// Of an image, or of what goes to the clipboard.
    #[test]
    fn a_string_that_the_kill_cut_is_no_text() {
        for (drawing, rest) in
            [("\x1b]52;c;QUJD", "REVG\x07"), ("\x1b_Ga=T;QUJD", "REVG\x1b\\"), ("\x1b_Ga=T;QUJD", "REVG")]
        {
            let drawing = format!("\x1b[3;1Hediting{drawing}");
            assert_eq!(left(&[&drawing, &format!("{rest}\r\nKilled\r\n$ ")], 1, false)[1], "\r\nKilled\r\n$ ");
        }
    }

    /// Those of a shell are strings too.
    #[test]
    fn a_mark_that_comes_first_stays() {
        let prompt = "\x1b]133;D;137\x07\x1b]133;A\x07$ ";
        assert_eq!(left(&["\x1b[3;1Hediting", prompt], 1, false), ["", prompt]);
        assert_eq!(left(&["\x1b[3;1Hediting", REASON, prompt], 2, false), [REASON, prompt]);
    }

    /// Some draw only from where they are, and it would go over what the shell has above.
    #[test]
    fn nothing_goes_up_before_the_prompt() {
        let frame = "\x1b[2K\x1b[1A\x1b[2K\x1b[1A\x1b[2K\x1b[Gone\r\ntwo\r\n";
        let [_, rest] = left(&[frame, &format!("{frame}{PROMPT}")], 1, false);
        assert!(!rest.split("\x1b]133").next().unwrap().contains("\x1b[1A"), "{rest:?}");
    }

    /// Some shells say nothing of where their prompt is.
    #[test]
    fn no_prompt_takes_the_reason_away() {
        for prompt in ["$ ", "\r\n~/x \x1b[K\r\n\x1b[32m$ \x1b[0m\x1b[J", "\x1b7\x1b[1;70H12:12\x1b8$ "] {
            for is_still in [false, true] {
                let [reason, rest] = left(&[PICTURES[0], REASON, prompt], 2, is_still);
                assert_eq!(reason, REASON);
                // One that draws loses what's before that: it may have been of the program.
                assert!(rest == prompt || rest == "$ ", "{rest:?}");
            }
        }
    }

    #[test]
    fn what_was_drawn_last_is_no_reason() {
        assert_eq!(left(&["\x1b[3;1Hediting", "$ "], 1, true), ["", "$ "]);
        assert_eq!(left(&["\x1b[3;1Hediting", "\r\nthe end\r\n", "$ "], 2, true), ["the end\r\n", "$ "]);
        assert_eq!(left(&["\x1b[3;1Hone\r\n", "two\r\n"], 2, true), ["one\r\ntwo\r\n", ""], "the first may be one");
    }

    #[test]
    fn a_word_with_no_end_of_its_line_is_drawn_unless_nothing_else_came_for_a_while() {
        assert_eq!(left(&["\x1b[3;1H", "editing", PROMPT], 2, false), ["", PROMPT]);
        assert_eq!(left(&["\x1b[3;1H", "the end", PROMPT], 2, true), ["the end", PROMPT]);
    }

    /// It was killed as it drew, and its last words are read together with the first ones of the shell.
    #[test]
    fn a_prompt_is_whole_though_nobody_knows_where_it_begins() {
        let drawing = "\x1b[3;1Hediting\x1b[3;1Hedit";
        let rest = |after: &str| {
            let [reason, rest] = left(&[drawing, after], 1, false);
            assert_eq!(reason, "", "{after:?}");
            rest
        };
        assert_eq!(rest(&format!("ing{drawing}{PROMPT}")), PROMPT.split_at(PROMPT.find("\x1b]133").unwrap()).1);
        assert_eq!(rest(&format!("ing{drawing}\r\nKilled\r\n$ \x1b[K")), "edit\r\nKilled\r\n$ \x1b[K");
        assert_eq!(rest(&format!("{drawing}$ ")), "edit$ ");
        assert_eq!(rest("\x1b[?2004h$ \x1b[K"), "\x1b[?2004h$ \x1b[K");
        assert_eq!(left(&["\x1b[3;1Hediting\x1b[38;5", "sh: killed\r\n$ "], 1, false)[1], "sh: killed\r\n$ ");
    }

    /// Another program took the screen before anybody saw that the first was over.
    #[test]
    fn only_the_last_program_counts() {
        assert_eq!(left(&["one\r\n", "\x1b[?1049h\x1b[Htwo", "\r\nthree\r\n"], 1, true), ["", "\r\nthree\r\n"]);
    }

    #[test]
    fn a_reason_is_only_text_and_colors_and_no_longer_than_a_window() {
        let words = "\x1b]0;title\x07\n\x1b[31mred\x1b[?1000h\x1b(B\nnext\x07\r\n";
        assert_eq!(left(&["\x1b[H", words], 2, true)[0], "\x1b[31mred\r\nnext\r\n");
        let lines = |from: usize| (from..20).fold(String::new(), |lines, line| lines + &line.to_string() + "\r\n");
        let [many, last] = [0, 10].map(lines);
        assert_eq!(left(&["\x1b[H", &many], 2, true)[0], last);
    }

    #[test]
    fn a_shell_that_says_who_was_killed_goes_on_at_the_left() {
        let said = at_the_left(b"killed\n%  \r \r\x1b]133;A\x07a\nb");
        assert_eq!(said, b"killed\r\n%  \r \r\x1b]133;A\x07a\nb");
        assert_eq!(at_the_left(b"killed\r\n$ "), b"killed\r\n$ ");
        assert_eq!(at_the_left(b"killed\n\x1b[?1049ha\nb"), b"killed\r\n\x1b[?1049ha\nb");
    }

    #[test]
    fn it_keeps_only_so_much() {
        let mut words = LastWords::default();
        let line = "a long line\r\n".repeat(1000);
        for _ in 0..100 {
            words.add(line.as_bytes(), true, false);
            words.own();
            assert!(words.bytes.len() <= 2 * MOST + line.len());
        }
        words.add(b"$ ", true, true);
        let Left { reason, rest } = words.take(2);
        assert_eq!((reason.as_slice(), rest.as_slice()), (&b"a long line\r\na long line\r\n"[..], &b"$ "[..]));
    }

    #[test]
    fn a_sequence_that_was_cut_hides_nothing() {
        let kinds =
            |bytes: &str| Pieces(bytes.as_bytes()).map(|piece| (piece.kind, piece.bytes.len())).collect::<Vec<_>>();
        assert_eq!(kinds("\x1b[38;5\x1b[Hx"), [(Kind::Other, 6), (Kind::Place, 3), (Kind::Text, 1)]);
        assert_eq!(kinds("\x1b]0;a\x1b[Hx"), [(Kind::Other, 5), (Kind::Place, 3), (Kind::Text, 1)]);
        assert_eq!(kinds("é\x1b"), [(Kind::Text, 2), (Kind::Other, 1)]);
    }
}
