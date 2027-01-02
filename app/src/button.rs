//! A few buttons at the right end of a window's title bar, each with a drawing made of lines. They are the bar's, so
//! macOS gives them the color of what else is there, and they go where the bar goes: with it in full screen. A window
//! whose bar doesn't show keeps them out of the bar, since what is in one has its place in the window, seen or not,
//! over the terminal.

use std::ptr;

use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
    ffi::{OBJC_ASSOCIATION_RETAIN_NONATOMIC, objc_getAssociatedObject, objc_setAssociatedObject},
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBezierPath, NSButton, NSCellImagePosition, NSImage, NSLayoutAttribute, NSLineCapStyle,
    NSResponder, NSTitlebarAccessoryViewController, NSView, NSViewController, NSWindow,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};

/// From the middle of one drawing to the middle of the next, in points. Each button is this wide and they touch: a
/// double click between two of them would be the title bar's, which zooms the window.
const PITCH: f64 = 30.0;
/// From the middle of the last drawing to the edge of the window: a drawing of 14 is then 14 from the edge. macOS
/// keeps the corner of a window for whoever resizes it, and a click there never arrives: real clicks stopped 10 points
/// from the right edge and 8 from the top, and arrived 15 from the edge. The last button goes as far as the edge.
const EDGE: f64 = 21.0;
/// As high as a title bar, which stretches them anyway.
const HEIGHT: f64 = 28.0;

/// What a button shows: these lines with round ends in a square with this side, `thick` wide, and what it says to
/// a mouse that stays over it.
pub struct Face<'a> {
    pub lines: &'a [[[f64; 2]; 2]],
    pub side: f64,
    pub thick: f64,
    pub says: &'a str,
}

/// Under this, a window keeps the buttons that its bar has or not. Only where it is counts.
static KEPT: u8 = 0;

/// Makes this many buttons for the right end of the title bar of this window, which `show_buttons` puts there.
///
/// `tell` hears each click, and which button it was on, from the left. False if it's not the main thread.
#[must_use]
pub fn add_buttons(window: &NSWindow, many: usize, tell: impl Fn(usize) + 'static) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let holder = Holder::new(main, Box::new(tell));
    let row = NSView::initWithFrame(main.alloc(), NSRect::new(NSPoint::ZERO, NSSize::new(left_of(many, many), HEIGHT)));
    for which in 0..many {
        let frame = NSRect::new(NSPoint::new(left_of(which, many), 0.0), NSSize::new(width_of(which, many), HEIGHT));
        let button = NSButton::initWithFrame(main.alloc(), frame);
        button.setBordered(false);
        button.setTitle(&NSString::new());
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        button.setTag(which.cast_signed());
        // SAFETY: the holder has a method `clicked:`, and lives for as long as the button, which is in its view.
        unsafe { button.setTarget(Some(&holder)) };
        // SAFETY: that method takes what sends it, as an action does.
        unsafe { button.setAction(Some(sel!(clicked:))) };
        row.addSubview(&button);
    }
    holder.setView(&row);
    holder.setLayoutAttribute(NSLayoutAttribute::Trailing);
    let (window, kept) = (ptr::from_ref(window).cast::<AnyObject>().cast_mut(), Retained::as_ptr(&holder));
    // SAFETY: both are alive, the window retains what it keeps, and the key is only an address.
    unsafe {
        objc_setAssociatedObject(
            window,
            ptr::from_ref(&KEPT).cast(),
            kept.cast_mut().cast(),
            OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
    true
}

/// Where this button begins in the row of them all, and the width of the row for one past the last.
fn left_of(which: usize, many: usize) -> f64 {
    (0..which.min(many)).map(|before| width_of(before, many)).sum()
}

/// The last one is wider, as far as the edge of the window.
fn width_of(which: usize, many: usize) -> f64 {
    if which + 1 == many { PITCH / 2.0 + EDGE } else { PITCH }
}

/// Puts the buttons of this window in its title bar, or takes them out of there.
///
/// Hiding isn't enough: a window with no bar has its terminal where the bar was, and for a click in that corner it
/// found what holds a hidden button, and not the terminal.
pub fn show_buttons(window: &NSWindow, shows: bool) {
    let Some(holder) = holder(window) else { return };
    let at = window.titlebarAccessoryViewControllers().iter().position(|one| one.downcast::<Holder>().is_ok());
    match (shows, at) {
        (true, None) => window.addTitlebarAccessoryViewController(&holder),
        (false, Some(at)) => window.removeTitlebarAccessoryViewControllerAtIndex(at.cast_signed()),
        _ => {}
    }
}

/// Gives this button of the window, from the left, another drawing and other words.
pub fn draw_button(window: &NSWindow, which: usize, face: &Face) {
    let Some(buttons) = holder(window).map(|holder| holder.view().subviews()) else { return };
    let Some(button) = buttons.iter().nth(which).and_then(|button| button.downcast::<NSButton>().ok()) else { return };
    // A button has its picture in its middle, and the last one is wider than the others only to its right: what its
    // picture has more than its drawing, with nothing in it, keeps the drawing where the middle of the others would be.
    let aside = if which + 1 == buttons.len() { EDGE - PITCH / 2.0 } else { 0.0 };
    button.setImage(Some(&picture(face, aside)));
    button.setToolTip(Some(&NSString::from_str(face.says)));
}

/// Black on nothing, which macOS takes as a shape to color. `aside` is how much wider than its drawing it is, at the
/// right.
fn picture(face: &Face, aside: f64) -> Retained<NSImage> {
    let (lines, thick) = (face.lines.to_vec(), face.thick);
    let draw = RcBlock::new(move |_: NSRect| {
        let path = NSBezierPath::bezierPath();
        path.setLineWidth(thick);
        path.setLineCapStyle(NSLineCapStyle::Round);
        for [[from_x, from_y], [to_x, to_y]] in &lines {
            path.moveToPoint(NSPoint::new(*from_x, *from_y));
            path.lineToPoint(NSPoint::new(*to_x, *to_y));
        }
        path.stroke();
        Bool::YES
    });
    let size = NSSize::new(face.side + aside, face.side);
    let picture = NSImage::imageWithSize_flipped_drawingHandler(size, true, &draw);
    picture.setTemplate(true);
    picture
}

/// What holds the buttons of this window, in its bar or out of it.
fn holder(window: &NSWindow) -> Option<Retained<Holder>> {
    // SAFETY: the window is alive, and the key is only an address.
    let kept = unsafe { objc_getAssociatedObject(ptr::from_ref(window).cast(), ptr::from_ref(&KEPT).cast()) };
    // SAFETY: only `add_buttons` keeps something under this key, and that's a holder, alive while the window is.
    unsafe { Retained::retain(kept.cast_mut().cast::<Holder>()) }
}

type Tell = Box<dyn Fn(usize)>;

define_class!(
    // SAFETY: a controller of what is in a title bar is made to have subclasses, and this has no Drop.
    #[unsafe(super(NSTitlebarAccessoryViewController, NSViewController, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SofyaBarButton"]
    #[ivars = Tell]
    struct Holder;

    impl Holder {
        #[unsafe(method(clicked:))]
        fn clicked(&self, button: &NSButton) {
            (self.ivars())(button.tag().cast_unsigned());
        }
    }
);

impl Holder {
    fn new(main: MainThreadMarker, tell: Tell) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(tell);
        // SAFETY: how a controller with no file for its view begins.
        unsafe { msg_send![super(this), init] }
    }
}
