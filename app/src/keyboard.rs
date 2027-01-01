//! What the keyboard of this Mac has on a key.

use std::{ffi::c_void, ptr};

use objc2::MainThreadMarker;

/// The key above Tab on a keyboard as in the United States, and on one as in Europe, which has one key more.
const ABOVE_TAB: [u16; 2] = [0x32, 0x0a];
const EUROPEAN: u32 = u32::from_be_bytes(*b"ISO ");
const JAPANESE: u32 = u32::from_be_bytes(*b"JIS ");
/// What a label on the key would say, without waiting for a letter to put an accent on.
const DISPLAY: u16 = 3;
const NO_DEAD_KEYS: u32 = 1;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn LMGetKbdType() -> u8;
    fn KBGetLayoutType(keyboard: i16) -> u32;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, name: *const c_void) -> *const c_void;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(object: *const c_void);
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        room: usize,
        long: *mut usize,
        text: *mut u16,
    ) -> i32;
}

/// What the key above Tab types, with the layout and the keyboard of this moment.
///
/// None if there's no such key, as on a Japanese keyboard, or if its text isn't known. macOS only says so on the main
/// thread, and ends an app that asks on another.
#[must_use]
pub fn key_above_tab() -> Option<String> {
    MainThreadMarker::new()?;
    // SAFETY: it takes nothing, and returns a number.
    let keyboard = unsafe { LMGetKbdType() };
    // SAFETY: as above, and any number is fine.
    let key = match unsafe { KBGetLayoutType(keyboard.into()) } {
        JAPANESE => return None,
        EUROPEAN => ABOVE_TAB[1],
        _ => ABOVE_TAB[0],
    };
    // SAFETY: it takes nothing. What it returns is ours to release.
    let source = unsafe { TISCopyCurrentKeyboardLayoutInputSource() };
    if source.is_null() {
        return None;
    }
    // SAFETY: a constant of the system.
    let name = unsafe { kTISPropertyUnicodeKeyLayoutData };
    // SAFETY: both are there, and the data belongs to the source.
    let data = unsafe { TISGetInputSourceProperty(source, name) };
    let text = if data.is_null() { None } else { translate(data, key, keyboard) };
    // SAFETY: it's ours, and nothing uses it after this.
    unsafe { CFRelease(source) };
    text
}

/// `data` has to be that of a keyboard layout.
fn translate(data: *const c_void, key: u16, keyboard: u8) -> Option<String> {
    // SAFETY: the caller says that it's a CFData.
    let layout = unsafe { CFDataGetBytePtr(data) };
    let (mut dead, mut long, mut text) = (0, 0, [0; 8]);
    // SAFETY: the layout lives as long as its data, and `text` has the room that this says.
    let failed = unsafe {
        UCKeyTranslate(
            layout,
            key,
            DISPLAY,
            0,
            keyboard.into(),
            NO_DEAD_KEYS,
            ptr::from_mut(&mut dead),
            text.len(),
            ptr::from_mut(&mut long),
            text.as_mut_ptr(),
        )
    };
    let text = String::from_utf16(text.get(..long)?).ok()?;
    (failed == 0 && !text.trim().is_empty()).then_some(text)
}
