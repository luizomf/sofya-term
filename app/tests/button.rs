//! The button at the right end of a title bar: out of the bar until it's shown, it draws the lines that it's given,
//! says its words and tells each click.
#![cfg(target_os = "macos")]

use std::{cell::Cell, rc::Rc};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBitmapImageRep, NSButton, NSImage,
    NSLayoutAttribute, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use sofya_app::{Face, add_button, draw_button, show_button};

const FRAME: [[[f64; 2]; 2]; 4] =
    [[[1.5, 2.5], [12.5, 2.5]], [[12.5, 2.5], [12.5, 11.5]], [[12.5, 11.5], [1.5, 11.5]], [[1.5, 11.5], [1.5, 2.5]]];

/// How many dots of the picture have ink, and how many of those are in its right half.
fn ink(picture: &NSImage) -> [usize; 2] {
    let data = picture.TIFFRepresentation().expect("a picture");
    let dots = NSBitmapImageRep::imageRepWithData(&data).expect("its dots");
    let (wide, high) = (dots.pixelsWide(), dots.pixelsHigh());
    let has_ink = |x, y| dots.colorAtX_y(x, y).is_some_and(|color| color.alphaComponent() > 0.5);
    let inked: Vec<_> =
        (0..wide).flat_map(|x| (0..high).map(move |y| (x, y))).filter(|(x, y)| has_ink(*x, *y)).collect();
    [inked.len(), inked.iter().filter(|(x, _)| *x >= wide / 2).count()]
}

fn button(window: &NSWindow) -> Retained<NSButton> {
    let holders = window.titlebarAccessoryViewControllers();
    assert_eq!(holders.len(), 1, "one button");
    holders.objectAtIndex(0).view().downcast().expect("a button")
}

fn main() {
    let main = MainThreadMarker::new().expect("the main thread");
    NSApplication::sharedApplication(main).setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(400.0, 300.0));
    let (style, backing) = (NSWindowStyleMask::Titled, NSBackingStoreType::Buffered);
    // SAFETY: a window of its own class, which the next line keeps from being freed twice.
    let window =
        unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(main.alloc(), frame, style, backing, true) };
    // SAFETY: what holds it here frees it.
    unsafe { window.setReleasedWhenClosed(false) };

    show_button(&window, true); // there's none yet
    let clicks = Rc::new(Cell::new(0));
    let heard = Rc::clone(&clicks);
    assert!(add_button(&window, move || heard.set(heard.get() + 1)));
    // Whatever is in a bar has its place in the window, and takes the clicks there, seen or not.
    assert_eq!(window.titlebarAccessoryViewControllers().len(), 0, "the bar has nothing until it's shown");
    for _ in 0..2 {
        show_button(&window, true);
    }
    let holder = window.titlebarAccessoryViewControllers().objectAtIndex(0);
    assert_eq!(holder.layoutAttribute(), NSLayoutAttribute::Trailing, "at the end of the bar");
    let button = button(&window);
    assert!(button.window().is_some() && !button.isHiddenOrHasHiddenAncestor());

    draw_button(&window, &Face { lines: &FRAME, side: 14.0, thick: 1.1, says: "Show" });
    let empty = button.image().expect("a drawing");
    assert!(empty.isTemplate(), "the system gives it the color of the bar");
    assert_eq!(empty.size(), NSSize::new(14.0, 14.0));
    // Real clicks on a Mac: none arrives 10 points from the right edge of a window and 8 from its top, and all do
    // from 15 points on. The drawing is in the middle of the button, which ends where the window does.
    let after = (button.frame().size.width - empty.size().width) / 2.0;
    assert!(after >= 14.0, "its drawing is in the corner that macOS keeps: {after} from the edge");
    assert_eq!(button.toolTip().map(|says| says.to_string()).as_deref(), Some("Show"));
    let [all, right] = ink(&empty);
    assert!(all > 30 && right * 2 > all / 2 && right < all, "a frame: {all} dots, {right} at the right");

    let mut lines = FRAME.to_vec();
    lines.extend([9.0, 9.5, 10.0, 10.5, 11.0, 11.5, 12.0].map(|x| [[x, 3.5], [x, 10.5]]));
    draw_button(&window, &Face { lines: &lines, side: 14.0, thick: 1.1, says: "Hide" });
    let full = button.image().expect("another drawing");
    assert_eq!(button.toolTip().map(|says| says.to_string()).as_deref(), Some("Hide"));
    let [more, more_right] = ink(&full);
    assert!(more - all > 15 && more - all == more_right - right, "its right side is full: {more} and {more_right}");

    assert_eq!(clicks.get(), 0);
    for _ in 0..2 {
        // SAFETY: it's sent by nobody, and what hears it takes anything.
        unsafe { button.performClick(None) };
    }
    assert_eq!(clicks.get(), 2, "each click is told");
    for _ in 0..2 {
        show_button(&window, false);
    }
    assert_eq!(window.titlebarAccessoryViewControllers().len(), 0, "the bar has nothing of it again");
    assert!(button.window().is_none());
    show_button(&window, true);
    assert_eq!(self::button(&window), button, "and it's the same one when the bar is back");
    assert_eq!(button.toolTip().map(|says| says.to_string()).as_deref(), Some("Hide"), "as it was drawn last");
    // SAFETY: as above.
    unsafe { button.performClick(None) };
    assert_eq!(clicks.get(), 3);
}
