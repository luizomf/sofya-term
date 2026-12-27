//! The selection, moved by the keyboard: Shift and an arrow, as in Ghostty.

use libghostty_vt::{
    Terminal,
    error::Result,
    point::Space,
    selection::Adjustment::{self, Down, End, Home, Left, PageDown, PageUp, Right, Up},
    terminal::ScrollViewport,
};
use sofya_wire::{Action, Key};

/// Brings the end that moved last to where `key` says, and into view. False if it isn't for that, or
/// nothing is selected: then it's for the program.
pub fn stretch(terminal: &mut Terminal<'_>, key: &Key) -> Result<bool> {
    let Some(adjustment) = adjustment(key) else { return Ok(false) };
    let Some(mut selection) = terminal.selection()? else { return Ok(false) };
    selection.adjust(adjustment)?;
    let end = terminal.point_from_grid_ref(selection.end(), Space::Screen)?;
    terminal.set_selection(Some(selection))?;
    let Some(end) = end else { return Ok(true) };
    let row = usize::try_from(end.y).unwrap_or(usize::MAX);
    let (top, rows) = (usize::try_from(terminal.scrollbar()?.offset).unwrap_or(0), usize::from(terminal.rows()?));
    if row < top {
        terminal.scroll_viewport(ScrollViewport::Row(row))?;
    } else if row >= top + rows {
        terminal.scroll_viewport(ScrollViewport::Row(row + 1 - rows))?;
    }
    Ok(true)
}

fn adjustment(key: &Key) -> Option<Adjustment> {
    if key.action == Action::Release || !key.shift || key.ctrl || key.alt {
        return None;
    }
    Some(match key.code.as_str() {
        "ArrowLeft" => Left,
        "ArrowRight" => Right,
        "ArrowUp" => Up,
        "ArrowDown" => Down,
        "PageUp" => PageUp,
        "PageDown" => PageDown,
        "Home" => Home,
        "End" => End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use libghostty_vt::point::{Coordinate, Point};

    use super::*;
    use crate::words::selected as text;

    fn shift(code: &str) -> Key {
        Key { code: code.into(), action: Action::Press, shift: true, ctrl: false, alt: false, plain: None, text: None }
    }

    /// With what was printed, and the letter at the start of this row of the view selected.
    fn selected(output: &str, row: u32) -> Terminal<'static> {
        let mut terminal = Terminal::new(10, 3).unwrap();
        terminal.vt_write(output.as_bytes());
        let at = terminal.grid_ref(Point::Viewport(Coordinate { x: 0, y: row })).unwrap();
        terminal.set_selection(Some(terminal.select_word(at).finish().unwrap().unwrap())).unwrap();
        terminal
    }

    #[test]
    fn shift_and_an_arrow_move_the_end_of_what_is_selected() {
        let mut terminal = selected("one two\r\nthree", 0);
        for (code, expected) in [("ArrowRight", "one"), ("ArrowRight", "one t"), ("ArrowLeft", "one")] {
            assert!(stretch(&mut terminal, &shift(code)).unwrap());
            assert_eq!(text(&terminal).unwrap().unwrap(), expected);
        }
        assert!(stretch(&mut terminal, &shift("ArrowDown")).unwrap());
        assert_eq!(text(&terminal).unwrap().unwrap(), "one two\nthre");
    }

    #[test]
    fn the_view_follows_the_end() {
        let mut terminal = selected("1\r\n2\r\n3\r\n4\r\n5", 1);
        let top = |terminal: &Terminal<'_>| terminal.scrollbar().unwrap().offset;
        for (code, expected) in [("ArrowUp", 2), ("ArrowUp", 1), ("Home", 0), ("ArrowDown", 0), ("End", 2)] {
            assert!(stretch(&mut terminal, &shift(code)).unwrap());
            assert_eq!(top(&terminal), expected, "{code}");
        }
    }

    #[test]
    fn every_other_key_is_for_the_program() {
        let mut terminal = selected("one", 0);
        let arrow = shift("ArrowLeft");
        let others = [
            shift("KeyA"),
            Key { shift: false, ..arrow.clone() },
            Key { ctrl: true, ..arrow.clone() },
            Key { alt: true, ..arrow.clone() },
            Key { action: Action::Release, ..arrow.clone() },
        ];
        for key in others {
            assert!(!stretch(&mut terminal, &key).unwrap(), "{key:?}");
        }
        terminal.set_selection(None).unwrap();
        assert!(!stretch(&mut terminal, &arrow).unwrap(), "nothing is selected");
    }
}
