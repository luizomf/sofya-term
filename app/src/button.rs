//! A button at the right end of a window's title bar, with a drawing made of lines. It's the bar's, so macOS gives it
//! the color of what else is there, and it goes where the bar goes: with it in full screen. A window whose bar doesn't
//! show keeps it out of the bar, since what is in one has its place in the window, seen or not, over the terminal.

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
    NSBezierPath, NSButton, NSCellImagePosition, NSImage, NSLayoutAttribute, NSLineCapStyle, NSResponder,
    NSTitlebarAccessoryViewController, NSViewController, NSWindow,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};

/// How wide it is, in points: a drawing of 14 in its middle, which is then 14 from the edge of the window. macOS keeps
/// the corner of a window for whoever resizes it, and a click there never arrives: real clicks stopped 10 points from
/// the right edge and 8 from the top, and arrived 15 from the edge.
const WIDTH: f64 = 42.0;
/// As high as a title bar, which stretches it anyway.
const HEIGHT: f64 = 28.0;

/// What the button shows: these lines with round ends in a square with this side, `thick` wide, and what it says to
/// a mouse that stays over it.
pub struct Face<'a> {
    pub lines: &'a [[[f64; 2]; 2]],
    pub side: f64,
    pub thick: f64,
    pub says: &'a str,
}

/// Under this, a window keeps the button that its bar has or not. Only where it is counts.
static KEPT: u8 = 0;

/// Makes a button for the right end of the title bar of this window, which `show_button` puts there. `tell` hears
/// each click. False if it's not the main thread.
#[must_use]
pub fn add_button(window: &NSWindow, tell: impl Fn() + 'static) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let button = NSButton::initWithFrame(main.alloc(), NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, HEIGHT)));
    button.setBordered(false);
    button.setTitle(&NSString::new());
    button.setImagePosition(NSCellImagePosition::ImageOnly);
    let holder = Holder::new(main, Box::new(tell));
    // SAFETY: the holder has a method `clicked:`, and lives for as long as the button, which is its view.
    unsafe { button.setTarget(Some(&holder)) };
    // SAFETY: that method takes what sends it, as an action does.
    unsafe { button.setAction(Some(sel!(clicked:))) };
    holder.setView(&button);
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

/// Puts the button of this window in its title bar, or takes it out of there.
///
/// Hiding isn't enough: a window with no bar has its terminal where the bar was, and for a click in that corner it
/// found what holds a hidden button, and not the terminal.
pub fn show_button(window: &NSWindow, shows: bool) {
    let Some(holder) = holder(window) else { return };
    let at = window.titlebarAccessoryViewControllers().iter().position(|one| one.downcast::<Holder>().is_ok());
    match (shows, at) {
        (true, None) => window.addTitlebarAccessoryViewController(&holder),
        (false, Some(at)) => window.removeTitlebarAccessoryViewControllerAtIndex(at.cast_signed()),
        _ => {}
    }
}

/// Gives the button of this window another drawing, and other words.
pub fn draw_button(window: &NSWindow, face: &Face) {
    let Some(button) = holder(window).and_then(|holder| holder.view().downcast::<NSButton>().ok()) else { return };
    button.setImage(Some(&picture(face)));
    button.setToolTip(Some(&NSString::from_str(face.says)));
}

/// Black on nothing, which macOS takes as a shape to color.
fn picture(face: &Face) -> Retained<NSImage> {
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
    let picture = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(face.side, face.side), true, &draw);
    picture.setTemplate(true);
    picture
}

/// What holds the button of this window, in its bar or out of it.
fn holder(window: &NSWindow) -> Option<Retained<Holder>> {
    // SAFETY: the window is alive, and the key is only an address.
    let kept = unsafe { objc_getAssociatedObject(ptr::from_ref(window).cast(), ptr::from_ref(&KEPT).cast()) };
    // SAFETY: only `add_button` keeps something under this key, and that's a holder, alive while the window is.
    unsafe { Retained::retain(kept.cast_mut().cast::<Holder>()) }
}

type Tell = Box<dyn Fn()>;

define_class!(
    // SAFETY: a controller of what is in a title bar is made to have subclasses, and this has no Drop.
    #[unsafe(super(NSTitlebarAccessoryViewController, NSViewController, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SofyaBarButton"]
    #[ivars = Tell]
    struct Holder;

    impl Holder {
        #[unsafe(method(clicked:))]
        fn clicked(&self, _: &AnyObject) {
            (self.ivars())();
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
