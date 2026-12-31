//! A view that takes no text is left alone. winit's could be one some day.
#![cfg(target_os = "macos")]

use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::NSView;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct Plain;
);

fn main() {
    let view = Plain::alloc(MainThreadMarker::new().expect("the main thread"));
    // SAFETY: the initializer of a view.
    let view: Retained<Plain> = unsafe { msg_send![view, init] };
    assert!(!sofya_insert::take_text(&view));
    let added = Plain::class().instance_method(sel!(insertText:replacementRange:));
    assert!(added.is_none(), "it would take the text and drop it");
}
