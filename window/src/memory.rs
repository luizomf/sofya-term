//! What macOS keeps for this app between one window and the next.

use objc2_foundation::{NSUserDefaults, ns_string};

use crate::{
    settings,
    window::{FONT_SIZE, FONT_SIZES},
};

/// The size that the letters had last, or their own. Whoever writes another size in the settings wants
/// to see that one, whatever they had before.
pub fn font_size() -> f32 {
    let defaults = NSUserDefaults::standardUserDefaults();
    let [last, instead_of] =
        [ns_string!("FontSize"), ns_string!("FontSizeInsteadOf")].map(|key| defaults.floatForKey(key));
    one_of(last, instead_of, settings::now().size)
}

/// What nobody wrote down is zero.
fn one_of(last: f32, instead_of: f32, own: f32) -> f32 {
    // The first versions had no settings, and wrote only the first.
    let instead_of = if instead_of == 0.0 { FONT_SIZE } else { instead_of };
    if FONT_SIZES.contains(&last) && instead_of.total_cmp(&own).is_eq() { last } else { own }
}

pub fn keep_font_size(size: f32) {
    let defaults = NSUserDefaults::standardUserDefaults();
    defaults.setFloat_forKey(size, ns_string!("FontSize"));
    defaults.setFloat_forKey(settings::now().size, ns_string!("FontSizeInsteadOf"));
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
