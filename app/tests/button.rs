//! The buttons at the right end of a title bar: out of the bar until they're shown, each draws the lines that it's
//! given, says its words and tells its clicks.
#![cfg(target_os = "macos")]

use std::{cell::RefCell, rc::Rc};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBitmapImageRep, NSButton, NSImage,
    NSLayoutAttribute, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use sofya_app::{Face, add_buttons, draw_button, show_buttons};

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

/// Those of this window, from the left.
fn buttons(window: &NSWindow) -> Vec<Retained<NSButton>> {
    let holders = window.titlebarAccessoryViewControllers();
    assert_eq!(holders.len(), 1, "one row of them");
    let row = holders.objectAtIndex(0).view();
    row.subviews().iter().map(|button| button.downcast().expect("a button")).collect()
}

fn says(button: &NSButton) -> Option<String> {
    button.toolTip().map(|says| says.to_string())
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

    show_buttons(&window, true); // there's none yet
    let clicks = Rc::new(RefCell::new(vec![]));
    let heard = Rc::clone(&clicks);
    assert!(add_buttons(&window, 3, move |which| heard.borrow_mut().push(which)));
    // Whatever is in a bar has its place in the window, and takes the clicks there, seen or not.
    assert_eq!(window.titlebarAccessoryViewControllers().len(), 0, "the bar has nothing until they're shown");
    for _ in 0..2 {
        show_buttons(&window, true);
    }
    let holder = window.titlebarAccessoryViewControllers().objectAtIndex(0);
    assert_eq!(holder.layoutAttribute(), NSLayoutAttribute::Trailing, "at the end of the bar");
    let all = buttons(&window);
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|button| button.window().is_some() && !button.isHiddenOrHasHiddenAncestor()));

    // They touch, so that a double click between two is never the title bar's, and the row ends with the last.
    let row = holder.view().frame().size;
    let mut next = 0.0;
    for button in &all {
        let frame = button.frame();
        assert!((frame.origin.x - next).abs() < 0.01 && (frame.size.height - row.height).abs() < 0.01, "{frame:?}");
        next += frame.size.width;
    }
    assert!((next - row.width).abs() < 0.01, "{next} of {}", row.width);

    for (which, says) in ["Plus", "Cut", "Show"].into_iter().enumerate() {
        draw_button(&window, which, &Face { lines: &FRAME, side: 14.0, thick: 1.1, says });
    }
    draw_button(&window, 3, &Face { lines: &FRAME, side: 14.0, thick: 1.1, says: "there's no such button" });
    assert_eq!(
        all.iter().map(|button| says(button)).collect::<Vec<_>>(),
        [Some("Plus"), Some("Cut"), Some("Show")].map(|says| says.map(String::from))
    );
    // The middle of each drawing: as far from the next as the first two are, and the last one 21 from the end of the
    // row, which is the edge of the window. Real clicks on a Mac: none arrives 10 points from the right edge of a
    // window and 8 from its top, and all do from 15 points on, so a drawing of 14 begins 14 from the edge.
    let middles: Vec<_> = all
        .iter()
        .map(|button| {
            let (frame, picture) = (button.frame(), button.image().expect("a drawing").size());
            assert!(button.image().is_some_and(|picture| picture.isTemplate()), "the system gives it the bar's color");
            frame.origin.x + (frame.size.width - picture.width) / 2.0 + 7.0
        })
        .collect();
    let apart = middles[1] - middles[0];
    assert!(apart >= 24.0 && (middles[2] - middles[1] - apart).abs() < 0.01, "evenly: {middles:?}");
    assert!((row.width - middles[2] - 21.0).abs() < 0.01, "{middles:?} in {}", row.width);

    let last = &all[2];
    let empty = last.image().expect("a drawing");
    let [inked, right] = ink(&empty);
    assert!(inked > 30 && right > 0 && right < inked, "a frame: {inked} dots, {right} at the right");
    let mut lines = FRAME.to_vec();
    lines.extend([9.0, 9.5, 10.0, 10.5, 11.0, 11.5, 12.0].map(|x| [[x, 3.5], [x, 10.5]]));
    draw_button(&window, 2, &Face { lines: &lines, side: 14.0, thick: 1.1, says: "Hide" });
    let full = last.image().expect("another drawing");
    assert_eq!(says(last).as_deref(), Some("Hide"));
    assert_eq!(says(&all[1]).as_deref(), Some("Cut"), "only that one changed");
    let [more, _] = ink(&full);
    assert!(more - inked > 15, "its right side is full: {more} and {inked}");

    assert!(clicks.borrow().is_empty());
    for which in [0, 2, 2, 1] {
        // SAFETY: it's sent by nobody, and what hears it takes anything.
        unsafe { all[which].performClick(None) };
    }
    assert_eq!(*clicks.borrow(), [0, 2, 2, 1], "each click is told, and where it was");
    for _ in 0..2 {
        show_buttons(&window, false);
    }
    assert_eq!(window.titlebarAccessoryViewControllers().len(), 0, "the bar has nothing of them again");
    assert!(all.iter().all(|button| button.window().is_none()));
    show_buttons(&window, true);
    assert_eq!(buttons(&window), all, "and they are the same ones when the bar is back");
    assert_eq!(says(last).as_deref(), Some("Hide"), "as it was drawn last");
    // SAFETY: as above.
    unsafe { last.performClick(None) };
    assert_eq!(clicks.borrow().last(), Some(&2));
}
