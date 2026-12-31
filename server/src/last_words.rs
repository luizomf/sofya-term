//! Finds the last words of a program that had the whole screen, such as an ssh saying that its link was cut, in all
//! that it printed there. Nothing marks where they begin. But a picture is drawn, with each part put in its place,
//! while words just go on from where the cursor was, in one piece. And a program that goes on afterwards had more to
//! say.
//!
//! What comes after them is of the program that has the terminal next, usually a shell. It's kept with the marks around
//! its prompt, which no screen can give back.

use std::mem;

/// In bytes. It's much more than any last words, with room for some commands at a prompt that came before it was known
/// that the program was over.
const MOST: usize = 64 * 1024;
/// Begins the marks of a shell, for its prompt and its commands.
const MARK: &[u8] = b"\x1b]133;";
/// What takes the whole screen.
const WAYS_IN: [&[u8]; 3] = [b"\x1b[?1049h", b"\x1b[?1047h", b"\x1b[?47h"];
/// Asks for pastes to be marked. Without it each line of one would run.
const PASTES: &[u8] = b"\x1b[?2004h";

/// What was printed since the program began, or since it last went on after a silence.
#[derive(Debug, Default)]
pub struct LastWords {
    bytes: Vec<u8>,
    /// Where output began after all before it was read, so where a write began.
    starts: Vec<usize>,
    /// The last of these that came after a silence.
    rested: usize,
    /// The program was still there when this much was read.
    own: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// The last words of the program: text and its colors.
    pub reason: Vec<u8>,
    /// What came after them. From the first mark of a shell on, it's exactly as it came. So is the rest, if the program
    /// drew nothing there.
    pub rest: Vec<u8>,
    /// The program went to a new line and said nothing there yet, so the rest may begin with its last words.
    pub is_apart: bool,
}

impl LastWords {
    /// `starts` tells whether everything before this was read, and `is_still` whether that was a while ago.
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

    /// The program is still there, so all of this is its own.
    pub const fn own(&mut self) {
        self.own = self.bytes.len();
    }

    /// Whether another program took the whole screen after this one was last there.
    pub fn is_taken_again(&self) -> bool {
        enters(self.bytes.get(self.own..).unwrap_or_default()).is_some()
    }

    /// Drops whole lines, or the rest could begin in the middle of a sequence.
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

    /// Takes everything, with at most this many lines of the program.
    pub fn take(&mut self, lines: usize) -> Left {
        let mut words = mem::take(self);
        if let Some(at) = enters(words.bytes.get(words.own..).unwrap_or_default()) {
            words.forget(words.own + at);
        }
        let Self { bytes, starts, rested, own } = words;
        let own = end_of_string(&bytes, own);
        let (own, after) = bytes.split_at_checked(own).unwrap_or_default();
        let later: Vec<_> = starts.iter().filter_map(|start| start.checked_sub(own.len())).collect();
        // The last things that the program drew may come before the first mark of a shell.
        let mark = position(after, MARK);
        let (between, shell) = after.split_at_checked(mark.unwrap_or(after.len())).unwrap_or_default();
        let drawn = last_drawn(between, false);
        // Lines after the last escape are plain text, even if a sequence before them was cut, as when a link closes.
        let plain_from = own.iter().rposition(|byte| *byte == 0x1b).map_or(0, |at| at + 1);
        let line =
            starts.iter().copied().find(|start| *start >= plain_from && own.ends_with(b"\n")).unwrap_or(own.len());
        let picture = own.get(..line).unwrap_or_default();
        let said = own.get(said_from(own, &starts, last_drawn(picture, true))..).unwrap_or_default();
        // If something was drawn after them, they weren't the last words. But a prompt draws too, so a line that came
        // in a write of its own still counts. Words with no line end belong to the picture if they came right after it.
        let begins = own.len() - said.len();
        let is_line = said.ends_with(b"\n") && starts.contains(&begins);
        let is_said = said.contains(&b'\n') || rested >= begins;
        let surely = if is_said && (drawn == 0 || is_line) { said } else { &[] };
        let words = [surely, &lines_before(between, &later, drawn)].concat();
        let reason = last_lines(&plain(&words), lines).to_vec();
        let is_apart = reason.is_empty() && said.contains(&b'\n');
        let from = match said_from(between, &later, drawn) {
            _ if drawn == 0 => 0,
            // It may be the prompt.
            from if from == after.len() => drawn,
            from => from,
        };
        let between = between.get(from..).unwrap_or_default();
        // What the program asked for as it drew, such as the mouse, ends with it.
        let between = if drawn == 0 { between.to_vec() } else { to_show_again(between) };
        Left { reason, rest: [&between, shell].concat(), is_apart }
    }
}

/// Where the words after the last drawing begin. `drawn` is its end, though what was drawn there may be a word too.
fn said_from(bytes: &[u8], starts: &[usize], drawn: usize) -> usize {
    if starts.contains(&drawn) {
        return drawn;
    }
    let start = starts.iter().copied().find(|start| *start > drawn && *start < bytes.len());
    let end = start.unwrap_or(bytes.len());
    // If it has a line end, it may be a reason that was read together with the end of the picture.
    if bytes.get(drawn..end).is_some_and(|text| text.contains(&b'\n')) { drawn } else { end }
}

/// The lines that came before a drawing which is the shell's as likely as the program's: the last words and the prompt may
/// be read at once, and then nothing tells who drew. Only before a drawing that comes back, though, as the clock of a
/// prompt does: a picture goes on from wherever it is, and its last rows may begin a write too. Its other lines don't
/// count either, since they come after a drawing in the same write.
fn lines_before(bytes: &[u8], starts: &[usize], drawn: usize) -> Vec<u8> {
    let (mut lines, mut from, mut at) = (vec![], 0, 0);
    for piece in Pieces(bytes.get(..drawn).unwrap_or_default()) {
        let end = at + piece.bytes.len();
        if draws(&piece, false) {
            let start = starts.iter().copied().find(|start| (from..at).contains(start));
            let text = start.filter(|_| comes_back(&piece)).and_then(|start| bytes.get(start..at)).unwrap_or_default();
            let whole = text.iter().rposition(|byte| *byte == b'\n').map_or(0, |last| last + 1);
            lines.extend_from_slice(text.get(..whole).unwrap_or_default());
            from = end;
        }
        at = end;
    }
    lines
}

/// Whether this saves where the cursor is, to go back there after a drawing.
fn comes_back(piece: &Piece<'_>) -> bool {
    [&b"\x1b7"[..], b"\x1b[s"].contains(&piece.bytes)
}

/// Where the program's part ends if it was cut in the middle of a string, such as an image: the rest of that is no
/// text.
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

/// Whether this puts something in a place of its own. If it may be a shell's, what a prompt does in its own line doesn't
/// count. Going up does, since the shell's older text is there.
fn draws(piece: &Piece<'_>, is_own: bool) -> bool {
    piece.kind == Kind::Place || piece.kind == Kind::Near && (is_own || piece.bytes.ends_with(b"A"))
}

/// The end of the last thing that is put in a place of its own.
fn last_drawn(bytes: &[u8], is_own: bool) -> usize {
    let mut drawn = 0;
    let mut at = 0;
    for piece in Pieces(bytes) {
        at += piece.bytes.len();
        if draws(&piece, is_own) {
            drawn = at;
        }
    }
    drawn
}

fn only(bytes: &[u8], is_wanted: impl Fn(&Piece<'_>) -> bool) -> Vec<u8> {
    Pieces(bytes).filter(is_wanted).flat_map(|piece| piece.bytes).copied().collect()
}

/// What can be shown again on another screen: text, what a prompt does around its cursor, and its marks. The rest, such
/// as a bell or a mode of the mouse, was done already or was only for the program that ended.
pub fn to_show_again(bytes: &[u8]) -> Vec<u8> {
    only(bytes, |piece| match piece.kind {
        Kind::Text | Kind::Color | Kind::Near => true,
        Kind::Place => false,
        Kind::Other => piece.bytes.starts_with(MARK) || piece.bytes == PASTES,
    })
}

fn plain(bytes: &[u8]) -> Vec<u8> {
    let mut plain = at_the_left(&only(bytes, |piece| [Kind::Text, Kind::Color].contains(&piece.kind)));
    let begin = plain.iter().position(|byte| !b"\r\n".contains(byte)).unwrap_or(plain.len());
    plain.split_off(begin)
}

/// Has each line begin at the left, up to `ends_at_the_left`. Some programs set a mode where a line feed only goes
/// down, and one that is killed leaves it on. The shell undoes it, but only after it has said how the program ended.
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

/// Where the first prompt begins, or the next program that takes the whole screen: from there on the lines are left as
/// they are.
pub fn ends_at_the_left(bytes: &[u8]) -> Option<usize> {
    [&[MARK], &WAYS_IN[..]].concat().into_iter().filter_map(|end| position(bytes, end)).min()
}

fn last_lines(text: &[u8], count: usize) -> &[u8] {
    let body = text.strip_suffix(b"\n").unwrap_or(text);
    let ends = body.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n');
    let from = ends.map(|(at, _)| at + 1).nth(count.saturating_sub(1)).unwrap_or(0);
    text.get(from..).unwrap_or_default()
}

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
    /// It goes to a place on the screen or to a saved one, or changes what is there.
    Place,
    /// The same, but close to the cursor, as a prompt does too.
    Near,
    Other,
}

#[derive(Debug)]
struct Piece<'b> {
    kind: Kind,
    bytes: &'b [u8],
}

/// The text and the sequences, one by one. A sequence that is cut ends there.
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
            [0x1b, b' '..=b'/', _, ..] => (Kind::Other, 3), // chooses a character set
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

/// Tells a sequence by its parameters and its last letter.
fn kind(inside: &[u8], end: u8) -> Kind {
    match inside {
        [b'<'..=b'?', ..] | [.., b' '..=b'/'] => Kind::Other,
        _ if end == b'm' => Kind::Color,
        [b'2' | b'3', ..] if end == b'J' => Kind::Place, // the whole screen, and not only what is below
        _ if b"@EFHILMPSTXZ`abdefrsu".contains(&end) => Kind::Place,
        _ if b"ABCDGJK".contains(&end) => Kind::Near,
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an ssh said at its end, after the last drawing of the tmux, vim and less on its other side.
    const REASON: &str = "Connection to host closed by remote host.\r\nConnection to host closed.\r\n";
    const PICTURES: [&str; 4] = [
        "\x1b[1;23r\x1b[23;1H\n\x1b[Aflowing text\r\n\x1b[K\x1b[1;24r\x1b[23;1H",
        "\x1b[42m\x1b[39Xhost 12:12\x1b(B\x1b[m\x1b[?12l\x1b[?25h\x1b[5;17H\x1b[?1006l\x1b[?1006h\x1b[?1000h\x1b[?1002h",
        "\x1b[?25l\x1b[24;63H7\x1b[7;1H\x1b[?25h",
        "\r\x1b[Ka line of the file 47\r\n:\x1b[K",
    ];
    const PROMPT: &str = "\x1b[1m\x1b[7m%\x1b[27m\x1b[1m\x1b[0m   \r \r\x1b]133;D;137\x07\x1b]133;A;redraw=1\x07\r\x1b[0m\x1b[J$ \x1b[K\x1b[?2004h";

    /// Each piece begins after all before it was read. The program was still there after the first `own` of them.
    fn left(pieces: &[&str], own: usize, is_still: bool) -> [String; 2] {
        let mut words = LastWords::default();
        for (index, piece) in pieces.iter().enumerate() {
            words.add(piece.as_bytes(), true, is_still);
            if index < own {
                words.own();
            }
        }
        let Left { reason, rest, .. } = words.take(10);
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

    /// The link of an ssh may be cut while a tmux on its other side draws, and all of it is read at once.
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

    /// As of an image, or of a text for the clipboard.
    #[test]
    fn a_string_that_the_kill_cut_is_no_text() {
        for (drawing, rest) in
            [("\x1b]52;c;QUJD", "REVG\x07"), ("\x1b_Ga=T;QUJD", "REVG\x1b\\"), ("\x1b_Ga=T;QUJD", "REVG")]
        {
            let drawing = format!("\x1b[3;1Hediting{drawing}");
            assert_eq!(left(&[&drawing, &format!("{rest}\r\nKilled\r\n$ ")], 1, false)[1], "\r\nKilled\r\n$ ");
        }
    }

    #[test]
    fn a_mark_that_comes_first_stays() {
        let prompt = "\x1b]133;D;137\x07\x1b]133;A\x07$ ";
        assert_eq!(left(&["\x1b[3;1Hediting", prompt], 1, false), ["", prompt]);
        assert_eq!(left(&["\x1b[3;1Hediting", REASON, prompt], 2, false), [REASON, prompt]);
    }

    /// Going up would write over what the shell has there.
    #[test]
    fn nothing_goes_up_before_the_prompt() {
        let frame = "\x1b[2K\x1b[1A\x1b[2K\x1b[1A\x1b[2K\x1b[Gone\r\ntwo\r\n";
        let [_, rest] = left(&[frame, &format!("{frame}{PROMPT}")], 1, false);
        assert!(!rest.split("\x1b]133").next().unwrap().contains("\x1b[1A"), "{rest:?}");
    }

    /// Not every shell marks its prompt.
    #[test]
    fn no_prompt_takes_the_reason_away() {
        for prompt in ["$ ", "\r\n~/x \x1b[K\r\n\x1b[32m$ \x1b[0m\x1b[J", "\x1b7\x1b[1;70H12:12\x1b8$ "] {
            for is_still in [false, true] {
                let [reason, rest] = left(&[PICTURES[0], REASON, prompt], 2, is_still);
                assert_eq!(reason, REASON);
                // If the prompt draws, what is before that is lost, since it may be the program's.
                assert!(rest == prompt || rest == "$ ", "{rest:?}");
            }
        }
    }

    /// The server looks late on a busy machine, and reads all of it at once.
    #[test]
    fn a_reason_stays_though_nobody_knows_who_drew_after_it() {
        for picture in PICTURES {
            let clock = "\x1b7\x1b[1;70H12:12\x1b8$ ";
            for after in [vec![REASON, clock], vec![&[REASON, clock].concat()], vec!["\r\n", REASON, clock]] {
                assert_eq!(left(&[vec![picture], after.clone()].concat(), 1, false), [REASON, "$ "], "{after:?}");
            }
            let [first, last] = REASON.split_at(REASON.find('\n').unwrap() + 1).into();
            assert_eq!(left(&[picture, first, &[last, clock].concat()], 2, false), [REASON, "$ "]);
            let frame = format!("\x1b[2;1Hone\r\ntwo\r\n{clock}");
            assert_eq!(left(&[picture, &frame], 1, false), ["", "$ "], "the lines of a picture");
            let saved = "\x1b[s\x1b[1;70H12:12\x1b[u$ ";
            assert_eq!(left(&[picture, &[REASON, saved].concat()], 1, false), [REASON, "$ "], "saved the other way");
            let rows = "one\r\ntwo\r\n\x1b[5;1H";
            assert_eq!(left(&[picture, rows, "$ "], 1, false), ["", "$ "], "the rows that end a picture");
            assert_eq!(left(&[picture, &[rows, "$ "].concat()], 1, false), ["", "$ "], "and with the prompt");
        }
    }

    #[test]
    fn a_new_line_of_the_program_is_known_before_what_it_says_there() {
        let is_apart = |pieces: &[&str]| {
            let mut words = LastWords::default();
            for piece in pieces {
                words.add(piece.as_bytes(), true, false);
                words.own();
            }
            words.add(REASON.as_bytes(), true, false);
            words.take(10).is_apart
        };
        assert!(is_apart(&["\x1b[Hediting", "\r\n"]));
        assert!(!is_apart(&["\x1b[Hediting"]));
        assert!(!is_apart(&["\x1b[Hediting", "\r\nthe end\r\n"]), "those are its last words");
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

    /// A program was killed while it drew, and its last output is read together with the first of the shell.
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

    /// The second program took the screen before it was known that the first had ended.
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
        let Left { reason, rest, .. } = words.take(2);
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
