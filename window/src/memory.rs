//! What macOS keeps for this app between one window and the next.

use objc2_foundation::{NSUserDefaults, ns_string};

/// The size the letters had last, if someone ever changed it.
pub fn font_size() -> Option<f32> {
    let size = NSUserDefaults::standardUserDefaults().floatForKey(ns_string!("FontSize"));
    (size != 0.0).then_some(size)
}

pub fn keep_font_size(size: f32) {
    NSUserDefaults::standardUserDefaults().setFloat_forKey(size, ns_string!("FontSize"));
}

/// Makes a held letter repeat, instead of offering its accents.
pub fn let_keys_repeat() {
    NSUserDefaults::standardUserDefaults().setBool_forKey(false, ns_string!("ApplePressAndHoldEnabled"));
}
