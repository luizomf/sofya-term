//! Text, read off the screen: what is selected, and the addresses in it.

use libghostty_vt::{
    Terminal,
    error::{Error, Result},
    fmt::{Format, Formatter},
    grid_ref::GridRef,
    point::{Coordinate, Point, Space},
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
    let there = |index: u32| {
        let [x, y] = place(index, cols);
        terminal.grid_ref(Point::Viewport(Coordinate { x, y: y.into() }))
    };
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
    let length = |text: &str| u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    let first = start.y * u32::from(cols) + u32::from(start.x) + length(before);
    let cells = length(address);
    Ok((first..first.saturating_add(cells)).contains(&index).then(|| found(address.into(), first, cells, cols)))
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

    #[test]
    fn a_program_can_give_the_address_behind_a_text() {
        let output = "a \x1b]8;;https://a.b/\x1b\\link here\x1b]8;;\x1b\\ b";
        assert_eq!(link_in(output, [5, 0]), Some(("https://a.b/".into(), [2, 0], 9)));
        assert_eq!(link_in(output, [0, 0]), None);
    }
}
