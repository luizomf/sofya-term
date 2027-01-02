//! A button at the right end of a window's title bar, with a drawing made of lines. It's the bar's, so macOS gives it
//! the color of what else is there, and it goes where the bar goes: with it in full screen, and away when it hides.

use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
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

/// Puts a button at the right end of the title bar of this window, hidden until `show_button` shows it. `tell` hears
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
    // The button hides, and not what holds it: with that one hidden, the button was still seen in a window with no
    // bar, over the terminal, and took its clicks.
    button.setHidden(true);
    window.addTitlebarAccessoryViewController(&holder);
    true
}

/// Shows the button of this window, or hides it.
pub fn show_button(window: &NSWindow, shows: bool) {
    if let Some(holder) = holder(window) {
        holder.view().setHidden(!shows);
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

fn holder(window: &NSWindow) -> Option<Retained<Holder>> {
    window.titlebarAccessoryViewControllers().iter().find_map(|one| one.downcast::<Holder>().ok())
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
