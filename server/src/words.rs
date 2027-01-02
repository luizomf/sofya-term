//! Text read off the screen: the selection, the output of a command, and addresses.

use libghostty_vt::{
    Terminal,
    error::{Error, Result},
    fmt::{Extras, Format, Formatter},
    grid_ref::{GridRef, TrackedGridRef},
    point::{Coordinate, Point, Space},
    screen::{CellWide, Screen},
    selection::Selection,
};
use sofya_wire::{Capture, Link, Part};

const SCHEMES: [&str; 4] = ["https://", "http://", "mailto:", "file://"];
/// Endings of site names, for an address without its scheme. Those that are also the ending of a file or a folder, as
/// in `main.rs`, `README.md` and `Some.app/`, are left out.
const ENDINGS: [&str; 39] = [
    "ai", "ar", "at", "au", "be", "br", "ca", "ch", "cl", "co", "com", "de", "dev", "dk", "edu", "es", "eu", "fi",
    "fr", "gg", "gov", "ie", "io", "it", "jp", "ly", "me", "mx", "net", "nl", "no", "org", "pt", "se", "tv", "uk",
    "us", "uy", "xyz",
];
/// Characters that are never part of an address. The first is an empty cell.
pub const EDGES: [char; 14] = ['\0', ' ', '\t', '"', '\'', '`', '<', '>', '{', '}', '|', '│', '┃', '║'];

pub fn selected(terminal: &Terminal<'_>) -> Result<Option<String>> {
    let Some(selection) = terminal.selection()? else { return Ok(None) };
    Ok(Some(text(terminal, selection)?).filter(|text| !text.is_empty()))
}

/// A reference to where the cursor is now, which follows the text as it scrolls. None in the alternate screen, where
/// nothing is kept.
pub fn mark(terminal: &Terminal<'static>) -> Result<Option<TrackedGridRef<'static>>> {
    if terminal.active_screen()? == Screen::Alternate {
        return Ok(None);
    }
    let at = Coordinate { x: terminal.cursor_x()?, y: terminal.cursor_y()?.into() };
    terminal.track_grid_ref(Point::Active(at)).map(Some)
}

/// Moves a reference to the top of the screen, which was just erased: the text it was beside is gone, and what comes now
/// begins there. One that has scrolled away stays, with all that was printed since.
pub fn begin_again(terminal: &Terminal<'static>, reference: &mut Option<TrackedGridRef<'static>>) -> Result<()> {
    let row = reference.as_ref().map(|reference| reference.point(Space::Screen)).transpose()?.flatten();
    if row.is_some_and(|at| at.y >= first_row(terminal).unwrap_or(0)) {
        *reference = Some(terminal.track_grid_ref(Point::Active(Coordinate { x: 0, y: 0 }))?);
    }
    Ok(())
}

/// Where the cursor is. After a letter in the last column the terminal keeps it over that letter, and this gives the
/// cell after it.
fn cursor(terminal: &Terminal<'_>) -> Result<Coordinate> {
    let x = terminal.cursor_x()? + u16::from(terminal.is_cursor_pending_wrap()?);
    Ok(Coordinate { x, y: first_row(terminal)? + u32::from(terminal.cursor_y()?) })
}

/// The first row of the screen, below what has scrolled away.
pub fn first_row(terminal: &Terminal<'_>) -> Result<u32> {
    let total = u32::try_from(terminal.total_rows()?).unwrap_or(u32::MAX);
    Ok(total.saturating_sub(terminal.rows()?.into()))
}

/// The place of a command's output. `to` is None while it runs.
#[derive(Debug, Default)]
pub struct Printed {
    pub from: Option<TrackedGridRef<'static>>,
    pub to: Option<TrackedGridRef<'static>>,
}

/// The text that was asked for, or None if there's no such part.
///
/// Also whether its beginning is missing, because it scrolled out of what is kept or was erased.
pub fn capture(terminal: &Terminal<'_>, wanted: &Capture, output: &Printed) -> Result<Option<(String, bool)>> {
    let (rows, total) = (u32::from(terminal.rows()?), u32::try_from(terminal.total_rows()?).unwrap_or(u32::MAX));
    let part = match wanted.part {
        Part::Rows([first, last]) => {
            let first_of_screen = i64::from(total.saturating_sub(rows));
            let row = |row: i32| {
                let row = (first_of_screen + i64::from(row)).clamp(0, i64::from(total) - 1);
                u32::try_from(row).unwrap_or(0)
            };
            let [first, last] = [first.map_or(0, row), last.map_or_else(|| total.saturating_sub(1), row)];
            let end = Coordinate { x: terminal.cols()?.saturating_sub(1), y: first.max(last) };
            Some([Coordinate { x: 0, y: first.min(last) }, end])
        }
        Part::Output => {
            let Some(from) = &output.from else { return Ok(None) };
            if terminal.active_screen()? == Screen::Alternate {
                return Ok(None);
            }
            since(terminal, from, output.to.as_ref())?
        }
    };
    let is_cut = wanted.part == Part::Output && output.from.as_ref().is_some_and(|from| !from.has_value());
    let text = part.map_or_else(|| Ok(String::new()), |part| read(terminal, part, wanted))?;
    Ok(Some((text, is_cut)))
}

fn read(terminal: &Terminal<'_>, [start, end]: [Coordinate; 2], how: &Capture) -> Result<String> {
    let [start, end] = [terminal.grid_ref(Point::Screen(start))?, terminal.grid_ref(Point::Screen(end))?];
    let mut formatter = Formatter::new(terminal)?;
    formatter
        .set_format(if how.colored { Format::Vt } else { Format::Plain })?
        .set_extras(Extras::NONE)?
        .set_unwrap(how.joined)?
        .set_trim(true)?
        .set_selection(Some(terminal.select(start, end, false)))?;
    Ok(String::from_utf8_lossy(&formatter.format_alloc(None)?).replace("\r\n", "\n"))
}

/// Whether this text is in the output since `from`, or on the screen if there's no `from`.
pub fn has(terminal: &Terminal<'_>, text: &str, from: Option<&TrackedGridRef<'static>>) -> Result<bool> {
    let screen = Capture { part: Part::Rows([Some(0), None]), joined: true, colored: false };
    let is_whole = terminal.active_screen()? == Screen::Alternate;
    let printed = if let Some(from) = from.filter(|from| !is_whole && from.has_value()) {
        // To the end, since a program may leave the cursor above what it printed last, as in a box where one types.
        Some(read(terminal, [begin(terminal, from, cursor(terminal)?)?, end(terminal)?], &screen)?)
    } else {
        capture(terminal, &screen, &Printed::default())?.map(|(text, _)| text)
    };
    Ok(printed.is_some_and(|printed| printed.contains(text)))
}

/// What a program that draws its own screen showed when it got an Enter. It may draw its answer above the cursor, and draw
/// what it said before once more. So nothing tells where the answer begins, and its words only count once they are there
/// more often than before.
#[derive(Debug)]
pub struct Before {
    /// Where that screen began. None in the alternate one, where nothing is kept.
    top: Option<TrackedGridRef<'static>>,
    shown: String,
}

impl Before {
    pub fn new(terminal: &Terminal<'static>) -> Result<Self> {
        let is_kept = terminal.active_screen()? != Screen::Alternate;
        let top = is_kept.then(|| terminal.track_grid_ref(Point::Active(Coordinate { x: 0, y: 0 }))).transpose()?;
        Ok(Self { shown: below(terminal, top.as_ref())?, top })
    }

    /// Whether the program has printed this text since. None if it went to another screen or came back from one, where
    /// nothing can be compared.
    pub fn has_more(&self, terminal: &Terminal<'_>, text: &str) -> Result<Option<bool>> {
        if (terminal.active_screen()? == Screen::Alternate) != self.top.is_none() {
            return Ok(None);
        }
        let now = below(terminal, self.top.as_ref())?;
        Ok(Some(now.matches(text).count() > self.shown.matches(text).count()))
    }
}

/// All the text from this row on, or that of the screen if the row is gone.
fn below(terminal: &Terminal<'_>, top: Option<&TrackedGridRef<'static>>) -> Result<String> {
    let first = top.map(|top| top.point(Space::Screen)).transpose()?.flatten();
    let first = first.map_or_else(|| first_row(terminal), |first| Ok(first.y))?;
    let how = Capture { part: Part::Rows([None, None]), joined: true, colored: false };
    read(terminal, [Coordinate { x: 0, y: first }, end(terminal)?], &how)
}

/// The first and the last cell of the output, up to the cursor if it hasn't ended. None if it's empty.
fn since(
    terminal: &Terminal<'_>,
    from: &TrackedGridRef<'static>,
    to: Option<&TrackedGridRef<'static>>,
) -> Result<Option<[Coordinate; 2]>> {
    let end = match to {
        Some(to) => to.point(Space::Screen)?.unwrap_or(Coordinate { x: 0, y: 0 }),
        None => cursor(terminal)?,
    };
    up_to(terminal, begin(terminal, from, end)?, end)
}

/// The first cell of what was printed since `from`, with the cursor at `to` now.
fn begin(terminal: &Terminal<'_>, from: &TrackedGridRef<'static>, to: Coordinate) -> Result<Coordinate> {
    // A reference to a line that is gone leads to the first row.
    let start = from.point(Space::Screen)?.unwrap_or(Coordinate { x: 0, y: 0 });
    // A program may go above the reference and write there, without erasing the screen first. Everything on the screen
    // may be its own.
    Ok(if to.y < start.y { Coordinate { x: 0, y: to.y.min(first_row(terminal)?) } } else { start })
}

/// The last cell of the screen.
fn end(terminal: &Terminal<'_>) -> Result<Coordinate> {
    let rows = u32::try_from(terminal.total_rows()?).unwrap_or(u32::MAX);
    Ok(Coordinate { x: terminal.cols()?.saturating_sub(1), y: rows.saturating_sub(1) })
}

fn up_to(terminal: &Terminal<'_>, start: Coordinate, end: Coordinate) -> Result<Option<[Coordinate; 2]>> {
    if (end.y, end.x) <= (start.y, start.x) {
        return Ok(None);
    }
    let last = match end.x.checked_sub(1) {
        Some(x) => Coordinate { x, y: end.y },
        None => Coordinate { x: terminal.cols()?.saturating_sub(1), y: end.y.saturating_sub(1) },
    };
    Ok(Some([start, last]))
}

/// A line that wrapped to the next row is still one line.
fn text<'t>(terminal: &'t Terminal<'_>, selection: Selection<'t>) -> Result<String> {
    let mut formatter = Formatter::new(terminal)?;
    formatter.set_format(Format::Plain)?.set_unwrap(true)?.set_trim(true)?.set_selection(Some(selection))?;
    Ok(String::from_utf8_lossy(&formatter.format_alloc(None)?).into_owned())
}

/// The address at this column and row of the view: a link of the program, or one written in the text.
pub fn link(terminal: &Terminal<'_>, [col, row]: [u16; 2]) -> Result<Option<Link>> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    if col >= cols || row >= rows {
        return Ok(None);
    }
    let there = |index| cell(terminal, index, cols);
    let index = u32::from(row) * u32::from(cols) + u32::from(col);
    let address = target(there(index)?)?;
    if address.is_empty() {
        let address = written(terminal, there(index)?, index, cols)?;
        return Ok(address.map(|(address, first, end)| found(address, first, end - first, cols)));
    }
    let same = |index: u32| there(index).and_then(target).is_ok_and(|other| other == address);
    let first = (0..index).rev().take_while(|&index| same(index)).last().unwrap_or(index);
    let last = (index + 1..u32::from(cols) * u32::from(rows)).take_while(|&index| same(index)).last().unwrap_or(index);
    Ok(Some(found(address, first, last - first + 1, cols)))
}

/// The cell with this number, counted from the first one in view.
fn cell<'t>(terminal: &'t Terminal<'_>, index: u32, cols: u16) -> Result<GridRef<'t>> {
    let [x, y] = place(index, cols);
    terminal.grid_ref(Point::Viewport(Coordinate { x, y: y.into() }))
}

/// The link that the program gave to this cell, or nothing.
fn target(cell: GridRef<'_>) -> Result<String> {
    let mut buffer = vec![0; 256];
    let length = match cell.hyperlink_uri(&mut buffer) {
        Err(Error::OutOfSpace { required }) => {
            buffer.resize(required, 0);
            cell.hyperlink_uri(&mut buffer)?
        }
        length => length?,
    };
    buffer.truncate(length);
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

/// The whole address written at this cell of the view, if there's one.
pub fn address_at<'t>(terminal: &'t Terminal<'_>, at: Coordinate) -> Result<Option<Selection<'t>>> {
    let cols = terminal.cols()?;
    let index = at.y * u32::from(cols) + u32::from(at.x);
    let Some((_, first, end)) = written(terminal, cell(terminal, index, cols)?, index, cols)? else { return Ok(None) };
    Ok(Some(Selection::new(terminal, cell(terminal, first, cols)?, cell(terminal, end - 1, cols)?, false)))
}

/// The address in the text around `cell`, with its first cell and the one after its last.
fn written(terminal: &Terminal<'_>, cell: GridRef<'_>, index: u32, cols: u16) -> Result<Option<(String, u32, u32)>> {
    let Some(word) = terminal.select_word(cell).with_boundary_codepoints(&EDGES).finish()? else { return Ok(None) };
    // None when it begins above the view.
    let Some(start) = terminal.point_from_grid_ref(word.start(), Space::Viewport)? else { return Ok(None) };
    let text = text(terminal, word)?;
    let Some((before, address, scheme)) = address(&text) else { return Ok(None) };
    let first = after(terminal, start.y * u32::from(cols) + u32::from(start.x), before, cols)?;
    let end = after(terminal, first, address, cols)?;
    Ok((first..end).contains(&index).then(|| (format!("{scheme}{address}"), first, end)))
}

/// Splits a word into what comes before the address, the address, and the scheme that it lacks.
fn address(word: &str) -> Option<(&str, &str, &str)> {
    let site = without_punctuation(word.trim_start_matches(['(', '[', '*']));
    if is_site(site) {
        return Some((word.split_at_checked(word.find(site)?)?.0, site, "https://"));
    }
    let at = SCHEMES.iter().filter_map(|scheme| word.find(scheme)).min()?;
    let (before, address) = word.split_at_checked(at)?;
    Some((before, without_punctuation(address), ""))
}

/// Whether this is surely the address of a site, though it has no scheme: `www.` or a path tells it from other names
/// with a dot. Ghostty finds none of these.
fn is_site(address: &str) -> bool {
    let (host, has_path) = address.split_once('/').map_or((address, false), |(host, _)| (host, true));
    let is_label = |label: &str| {
        let fits = |character: char| matches!(character, 'a'..='z' | '0'..='9' | '-');
        !label.is_empty() && label.chars().all(fits) && !label.starts_with('-') && !label.ends_with('-')
    };
    let Some((name, ending)) = host.rsplit_once('.') else { return false };
    let is_named = name.strip_prefix("www.").is_some_and(|name| !name.is_empty());
    (has_path || is_named) && name.split('.').all(is_label) && ENDINGS.contains(&ending)
}

/// The cell after `text`, which is written from `index` on. A cell may hold several characters, as a letter and its
/// accent. A character may take two cells, or leave one empty at the edge.
fn after(terminal: &Terminal<'_>, mut index: u32, text: &str, cols: u16) -> Result<u32> {
    let mut left = text.chars().count();
    // Stops where the written text ends, if `text` somehow has more.
    while let Ok(next) = cell(terminal, index, cols) {
        if left == 0 && next.cell()?.wide()? != CellWide::SpacerTail {
            break;
        }
        let characters = match next.graphemes(&mut []) {
            Err(Error::OutOfSpace { required }) => required,
            length => length?,
        };
        left = left.saturating_sub(characters);
        index += 1;
    }
    Ok(index)
}

/// Drops the punctuation of the sentence around it.
pub fn without_punctuation(mut address: &str) -> &str {
    let mut left = address.chars();
    while let Some(last) = left.next_back() {
        let opened = |open: char| address.matches(open).count() >= address.matches(last).count();
        let belongs = match last {
            ')' => opened('('),
            ']' => opened('['),
            _ => !".,;:!?*_~".contains(last),
        };
        if belongs {
            break;
        }
        address = left.as_str();
    }
    address
}

fn place(index: u32, cols: u16) -> [u16; 2] {
    [index % u32::from(cols), index / u32::from(cols)].map(|at| u16::try_from(at).unwrap_or(u16::MAX))
}

pub fn found(address: String, first: u32, cells: u32, cols: u16) -> Link {
    Link { address, start: place(first, cols), cells: u16::try_from(cells).unwrap_or(u16::MAX) }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::terminal::ScrollViewport;

    use super::*;

    #[test]
    fn the_guide_says_how_many_lines_a_window_keeps() {
        let lines = format!("{},000 lines", crate::session::SCROLLBACK_LINES / 1000);
        let guide = include_str!("../../docs/using.md").replace("\n  ", " ");
        assert!(guide.contains(&format!("a window keeps the last {lines}")), "it's {lines}");
    }

    /// The link in this output, on a screen of 20 columns.
    fn link_in(output: &str, at: [u16; 2]) -> Option<(String, [u16; 2], u16)> {
        let mut terminal = Terminal::new(20, 4).unwrap();
        terminal.vt_write(output.as_bytes());
        link(&terminal, at).unwrap().map(|link| (link.address, link.start, link.cells))
    }

    #[test]
    fn an_address_is_found_without_the_sentence_around_it() {
        let output = "(see https://a.b/c).";
        assert_eq!(link_in(output, [8, 0]), Some(("https://a.b/c".into(), [5, 0], 13)));
        assert_eq!(link_in(output, [2, 0]), None);
        assert_eq!(link_in(output, [18, 0]), None, "the parenthesis");
        assert_eq!(link_in(output, [3, 2]), None, "nothing was written there");
        assert_eq!(link_in(output, [99, 99]), None);
        assert_eq!(without_punctuation("https://a/b_(c)"), "https://a/b_(c)");
    }

    #[test]
    fn a_site_is_found_without_its_scheme() {
        let output = "(at x.com.br/a).";
        assert_eq!(link_in(output, [5, 0]), Some(("https://x.com.br/a".into(), [4, 0], 10)));
        assert_eq!(link_in(output, [1, 0]), None);
        assert_eq!(link_in(output, [14, 0]), None, "the parenthesis");
        for (word, found) in [
            ("shop4you.example.com/made-by-hand", "shop4you.example.com/made-by-hand"),
            ("github.com/luizomf/dotfiles.", "github.com/luizomf/dotfiles"),
            ("**youtu.be/a_b?t=1**", "youtu.be/a_b?t=1"),
            ("(en.wikipedia.org/wiki/Rust_(language))", "en.wikipedia.org/wiki/Rust_(language)"),
            ("www.example.com,", "www.example.com"),
            ("web.archive.org/web/https://a.b/c", "web.archive.org/web/https://a.b/c"),
        ] {
            assert_eq!(address(word).map(|(_, address, scheme)| (address, scheme)), Some((found, "https://")));
        }
    }

    #[test]
    fn what_only_looks_like_a_site_is_no_link() {
        for word in [
            "main.rs",
            "README.md",
            "src/app.rs",
            "pending/terminal.md:12",
            "main.rs/lib.rs",
            "install.sh/x",
            "nvim.app/Contents",
            "conf.d/x.conf",
            "example.com",
            "1.2.3",
            "v1.2.3/notes",
            "192.168.0.1/24",
            "me@example.com",
            "me@example.com/x",
            "git@github.com:me/it.git",
            "example.com:/etc/hosts",
            "a.b.c()",
            "self.io.read()",
            "System.IO/x",
            "com.apple.dock/x",
            "./example.com/x",
            "~/example.com/x",
            "/srv/example.com/x",
            "../www.example.com/x",
            "www.rs",
            "www.com",
            "www.example.com.conf",
            "www..com/x",
            "-a.com/x",
            "and/or",
            "...",
            "/",
            "",
        ] {
            assert_eq!(address(word), None, "{word}");
        }
    }

    #[test]
    fn an_address_goes_on_in_the_next_row() {
        let output = "https://example.com/a/long/path end";
        let whole = ("https://example.com/a/long/path".into(), [0, 0], 31);
        assert_eq!(link_in(output, [3, 1]), Some(whole));
    }

    /// A separate accent takes no cell. An ideograph takes two, or three at the edge.
    #[test]
    fn an_address_is_as_long_as_the_cells_it_takes() {
        let wide = "漢 https://a.b/漢字x end";
        assert_eq!(link_in(wide, [16, 0]), Some(("https://a.b/漢字x".into(), [3, 0], 17)));
        assert_eq!(link_in(wide, [1, 1]), None, "the word after it");
        let accents = "e\u{301}: https://a.b/cafe\u{301}. x";
        assert_eq!(link_in(accents, [18, 0]), Some(("https://a.b/cafe\u{301}".into(), [3, 0], 16)));
        assert_eq!(link_in(accents, [19, 0]), None, "the point");
        let edge = "https://a.b/1234567漢 x";
        assert_eq!(link_in(edge, [1, 1]), Some(("https://a.b/1234567漢".into(), [0, 0], 22)));
        let before = "漢e\u{301}(https://a.b/c) x";
        assert_eq!(link_in(before, [16, 0]), Some(("https://a.b/c".into(), [4, 0], 13)));
        assert_eq!(link_in(before, [17, 0]), None, "the parenthesis");
    }

    #[test]
    fn an_address_that_goes_on_below_the_view_is_found_whole() {
        let mut terminal = Terminal::new(20, 2).unwrap();
        terminal.vt_write(b"one\r\nhttps://a.b/1234567890");
        terminal.scroll_viewport(ScrollViewport::Top).unwrap();
        let found = link(&terminal, [3, 1]).unwrap().unwrap();
        assert_eq!((found.address.as_str(), found.start, found.cells), ("https://a.b/1234567890", [0, 1], 22));
    }

    #[test]
    fn a_program_can_give_the_address_behind_a_text() {
        let output = "a \x1b]8;;https://a.b/\x1b\\link here\x1b]8;;\x1b\\ b";
        assert_eq!(link_in(output, [5, 0]), Some(("https://a.b/".into(), [2, 0], 9)));
        assert_eq!(link_in(output, [0, 0]), None);
    }
}
