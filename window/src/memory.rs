//! What the system keeps for this app between two windows.

use crate::{
    settings, system,
    window::{FONT_SIZE, FONT_SIZES},
};

const SIZE: &str = "FontSize";
const INSTEAD_OF: &str = "FontSizeInsteadOf";

/// The last font size, or the one of the settings. If somebody changes the settings, the new size wins.
pub fn font_size() -> f32 {
    let [last, instead_of] = system::kept([SIZE, INSTEAD_OF]);
    one_of(last, instead_of, settings::now().size)
}

/// A size that was never saved is 0.
fn one_of(last: f32, instead_of: f32, own: f32) -> f32 {
    // The first versions had no settings, and only saved `last`.
    let instead_of = if instead_of == 0.0 { FONT_SIZE } else { instead_of };
    if FONT_SIZES.contains(&last) && instead_of.total_cmp(&own).is_eq() { last } else { own }
}

pub fn keep_font_size(size: f32) {
    system::keep([(SIZE, size), (INSTEAD_OF, settings::now().size)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_size_in_the_settings_wins_over_the_last_one() {
        assert_eq!(one_of(0.0, 0.0, 15.0), 15.0, "nobody ever changed it");
        assert_eq!(one_of(20.0, 15.0, 15.0), 20.0);
        assert_eq!(one_of(20.0, 15.0, 16.0), 16.0);
        assert_eq!(one_of(20.0, 0.0, FONT_SIZE), 20.0, "from before there were settings");
        assert_eq!(one_of(-1.0, 15.0, 15.0), 15.0);
    }
}
