//! Text, read off the screen: what is selected, and the addresses in it.

use libghostty_vt::{
    Terminal,
    error::{Error, Result},
    fmt::{Format, Formatter},
    grid_ref::GridRef,
    point::{Coordinate, Point, Space},
    screen::CellWide,
    selection::Selection,
};
use sofya_wire::Link;

/// What a window knows how to open.
const SCHEMES: [&str; 4] = ["https://", "http://", "mailto:", "file://"];
/// None of these is in an address. The first is a cell where nothing was written.
const EDGES: [char; 14] = ['\0', ' ', '\t', '"', '\'', '`', '<', '>', '{', '}', '|', '│', '┃', '║'];

pub fn selected(terminal: &Terminal<'_>) -> Result<Option<String>> {
    let Some(selection) = terminal.selection()? else { return Ok(None) };
    Ok(Some(text(terminal, selection)?).filter(|text| !text.is_empty()))
}

/// A line that went on in the next row for lack of room is one line.
fn text<'t>(terminal: &'t Terminal<'_>, selection: Selection<'t>) -> Result<String> {
    let mut formatter = Formatter::new(terminal)?;
    formatter.set_format(Format::Plain)?.set_unwrap(true)?.set_trim(true)?.set_selection(Some(selection))?;
    Ok(String::from_utf8_lossy(&formatter.format_alloc(None)?).into_owned())
}

/// The address at this column and row of the view, given by the program or just written there.
pub fn link(terminal: &Terminal<'_>, [col, row]: [u16; 2]) -> Result<Option<Link>> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    if col >= cols || row >= rows {
        return Ok(None);
    }
    let there = |index| cell(terminal, index, cols);
    let index = u32::from(row) * u32::from(cols) + u32::from(col);
    let address = target(there(index)?)?;
    if address.is_empty() {
        return written(terminal, there(index)?, index, cols);
    }
    let same = |index: u32| there(index).and_then(target).is_ok_and(|other| other == address);
    let first = (0..index).rev().take_while(|&index| same(index)).last().unwrap_or(index);
    let last = (index + 1..u32::from(cols) * u32::from(rows)).take_while(|&index| same(index)).last().unwrap_or(index);
    Ok(Some(found(address, first, last - first + 1, cols)))
}

/// Counting from the first one of the view.
fn cell<'t>(terminal: &'t Terminal<'_>, index: u32, cols: u16) -> Result<GridRef<'t>> {
    let [x, y] = place(index, cols);
    terminal.grid_ref(Point::Viewport(Coordinate { x, y: y.into() }))
}

/// Where the program said that this cell leads, or nothing.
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

/// The address in the text around `cell`, if it's in one.
fn written(terminal: &Terminal<'_>, cell: GridRef<'_>, index: u32, cols: u16) -> Result<Option<Link>> {
    let Some(word) = terminal.select_word(cell).with_boundary_codepoints(&EDGES).finish()? else { return Ok(None) };
    // None when it starts above the view.
    let Some(start) = terminal.point_from_grid_ref(word.start(), Space::Viewport)? else { return Ok(None) };
    let text = text(terminal, word)?;
    let Some(at) = SCHEMES.iter().filter_map(|scheme| text.find(scheme)).min() else { return Ok(None) };
    let Some((before, address)) = text.split_at_checked(at) else { return Ok(None) };
    let address = without_punctuation(address);
    let first = after(terminal, start.y * u32::from(cols) + u32::from(start.x), before, cols)?;
    let end = after(terminal, first, address, cols)?;
    Ok((first..end).contains(&index).then(|| found(address.into(), first, end - first, cols)))
}

/// The cell after `text`, which is written from `index` on. A cell may have several characters, as
/// a letter and its accent, and one character may take two, or leave one empty at the edge.
fn after(terminal: &Terminal<'_>, mut index: u32, text: &str, cols: u16) -> Result<u32> {
    let mut left = text.chars().count();
    // Until what was written ends, if the text somehow has more.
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

/// Without what belongs to the sentence around it.
fn without_punctuation(mut address: &str) -> &str {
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

/// The column and row of a cell, counting from the first one.
fn place(index: u32, cols: u16) -> [u16; 2] {
    [index % u32::from(cols), index / u32::from(cols)].map(|at| u16::try_from(at).unwrap_or(u16::MAX))
}

fn found(address: String, first: u32, cells: u32, cols: u16) -> Link {
    Link { address, start: place(first, cols), cells: u16::try_from(cells).unwrap_or(u16::MAX) }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::terminal::ScrollViewport;

    use super::*;

    /// On a screen of 20 columns.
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
    fn an_address_goes_on_in_the_next_row() {
        let output = "https://example.com/a/long/path end";
        let whole = ("https://example.com/a/long/path".into(), [0, 0], 31);
        assert_eq!(link_in(output, [3, 1]), Some(whole));
    }

    /// An accent of its own takes no cell, and an ideograph two, or one more at the edge.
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
