//! A view that takes no text, as winit's could be some day, is left alone.
#![cfg(target_os = "macos")]

use objc2::{ClassType, MainThreadMarker, sel};
use objc2_app_kit::NSView;

fn main() {
    let view = NSView::new(MainThreadMarker::new().expect("the main thread"));
    assert!(!sofya_insert::take_text(&view));
    let added = NSView::class().instance_method(sel!(insertText:replacementRange:));
    assert!(added.is_none(), "nothing would do what ours leaves undone");
}
