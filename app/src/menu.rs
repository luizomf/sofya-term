//! The menus beside the one of the app, which winit makes.
//!
//! They show the keys, and don't take them: while a window of the app has the keyboard, each key with Command goes
//! there, since what it does may depend on what is open in that window. Only those of the app's own menu, such as
//! Command Q, are taken here.

use std::{
    cell::{OnceCell, RefCell},
    mem, ptr,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags as Flags, NSMenu, NSMenuItem, NSMenuItemBadge};
use objc2_foundation::{NSDictionary, NSInteger, NSNumber, NSString, NSUserDefaults, ns_string};

/// One line of a menu.
pub enum Line {
    Item { title: &'static str, keys: Keys, needs: Needs },
    Own(Own),
    Gap,
    Menu(Titled),
}

/// What has to have the keyboard for an item to do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    /// Any window, the one about the app included.
    Any,
    /// A window that the app works in. With the one about the app in front, somebody may have forgotten what is behind.
    Window,
}

/// A menu with its title.
pub type Titled = (&'static str, Vec<Line>);

/// What macOS does by itself to the windows of any app.
#[derive(Clone, Copy, Debug)]
pub enum Own {
    Zoom,
    BringAllToFront,
}

/// The keys at the right of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keys {
    None,
    /// One with Command.
    Command {
        key: char,
        shift: bool,
        option: bool,
        control: bool,
    },
    /// Keys that come one after another, which macOS 13 doesn't show.
    Told(String),
}

/// The menu with the windows of the app, and the one of help. macOS adds to both.
pub const WINDOW: &str = "Window";
pub const HELP: &str = "Help";

/// Adds `first` to the menu of the app, after its first line, and these menus beside it. `chosen` gets the place of an
/// item among all, `first` included, and whether a window of the app is in front.
///
/// False if there's no menu to add to: winit makes it as the event loop begins.
#[must_use]
pub fn show_menus(first: Vec<Line>, menus: Vec<Titled>, chosen: impl Fn(usize, bool) + 'static) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(main);
    let Some((old, own, own_menu)) = app.mainMenu().and_then(|bar| {
        let own = bar.itemAtIndex(0)?;
        let menu = own.submenu()?;
        Some((bar, own, menu))
    }) else {
        return false;
    };
    old.removeItem(&own); // an item can only be in one
    let mut maker = Maker { main, chooser: Chooser::new(main, Box::new(chosen)), needs: vec![] };
    for (line, at) in first.into_iter().zip(1..) {
        own_menu.insertItem_atIndex(&maker.item(line), at);
    }
    let bar = Bar::new(main);
    bar.addItem(&own);
    for (title, lines) in menus {
        let item = maker.item(Line::Menu((title, lines)));
        bar.addItem(&item);
        match title {
            WINDOW => app.setWindowsMenu(item.submenu().as_deref()),
            HELP => app.setHelpMenu(item.submenu().as_deref()),
            _ => {}
        }
    }
    app.setMainMenu(Some(&bar));
    let Maker { chooser, needs, .. } = maker;
    let _ = chooser.ivars().needs.set(needs);
    mem::forget(chooser); // an item doesn't keep its target
    true
}

thread_local! {
    /// The places of the items where a click would do nothing now. macOS asks about each as its menu opens.
    static IDLE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Gives another title to the item at this place, counted as for `chosen` in `show_menus`: one that says what a click
/// would do now. If that is nothing, the item is dim. Nothing, if there's no such item.
pub fn name_item(place: usize, title: &str, is_of_use: bool) {
    let Some(main) = MainThreadMarker::new() else { return };
    let Ok(tag) = NSInteger::try_from(place) else { return };
    let bar = NSApplication::sharedApplication(main).mainMenu();
    if let Some(item) = bar.and_then(|bar| item_at(&bar, tag)) {
        item.setTitle(&NSString::from_str(title));
        IDLE.with_borrow_mut(|idle| {
            idle.retain(|one| *one != place);
            idle.extend((!is_of_use).then_some(place));
        });
    }
}

/// The item of ours with this tag, in this menu or in one inside it. Those of macOS have a tag too, which is 0.
fn item_at(menu: &NSMenu, tag: NSInteger) -> Option<Retained<NSMenuItem>> {
    menu.itemArray().iter().find_map(|item| {
        let inside = item.submenu();
        let own = || (item.tag() == tag && item.action() == Some(sel!(chosen:))).then_some(item);
        inside.map_or_else(own, |inside| item_at(&inside, tag))
    })
}

/// Keeps macOS from adding a line for full screen to a menu called View, which has one. It only looks at this as the
/// app begins, so it has to come before the event loop.
pub fn keep_one_full_screen() {
    let without = NSDictionary::from_slices(
        &[ns_string!("NSFullScreenMenuItemEverywhere")],
        &[AsRef::<AnyObject>::as_ref(&*NSNumber::new_bool(false))],
    );
    // SAFETY: what is registered are names, with values that settings may have.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&without) };
}

/// Closes a window of the app that the system made, such as the one about the app, if that has the keyboard.
pub fn close_aside() {
    let Some(main) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(main);
    if let Some(aside) = app.keyWindow().filter(|_| !is_in_window(&app)) {
        aside.performClose(None);
    }
}

/// Whether the window with the keyboard is one that the app works in, and not a question or the one about the app.
fn is_in_window(app: &NSApplication) -> bool {
    let (key, main) = (app.keyWindow(), app.mainWindow());
    key.is_some_and(|key| main.is_some_and(|main| ptr::eq(&raw const *key, &raw const *main)))
}

/// Whether the key that the menus are asked about is a repeat, as when somebody holds it. An item is chosen once.
static IS_HELD: AtomicBool = AtomicBool::new(false);

struct Maker {
    main: MainThreadMarker,
    chooser: Retained<Chooser>,
    needs: Vec<Needs>,
}

impl Maker {
    fn item(&mut self, line: Line) -> Retained<NSMenuItem> {
        match line {
            Line::Gap => NSMenuItem::separatorItem(self.main),
            Line::Own(Own::Zoom) => self.named("Zoom", Some(sel!(zoom:))),
            Line::Own(Own::BringAllToFront) => self.named("Bring All to Front", Some(sel!(arrangeInFront:))),
            Line::Menu((title, lines)) => {
                let (item, menu) = (self.named(title, None), NSMenu::new(self.main));
                menu.setTitle(&NSString::from_str(title));
                for line in lines {
                    menu.addItem(&self.item(line));
                }
                item.setSubmenu(Some(&menu));
                item
            }
            Line::Item { title, keys, needs } => {
                let item = self.named(title, Some(sel!(chosen:)));
                item.setTag(NSInteger::try_from(self.needs.len()).unwrap_or(NSInteger::MAX));
                self.needs.push(needs);
                // SAFETY: it has a method `chosen:`, and lives as long as the app.
                unsafe { item.setTarget(Some(&self.chooser)) };
                show_keys(&item, keys);
                item
            }
        }
    }

    fn named(&self, title: &str, does: Option<Sel>) -> Retained<NSMenuItem> {
        let title = NSString::from_str(title);
        // SAFETY: what answers these takes the item, or is never asked: macOS dims an item that nobody answers.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(self.main.alloc(), &title, does, ns_string!("")) }
    }
}

fn show_keys(item: &NSMenuItem, keys: Keys) {
    match keys {
        Keys::Command { key, shift, option, control } => {
            item.setKeyEquivalent(&NSString::from_str(&key.to_string()));
            let mut flags = Flags::Command;
            flags.set(Flags::Shift, shift);
            flags.set(Flags::Option, option);
            flags.set(Flags::Control, control);
            item.setKeyEquivalentModifierMask(flags);
            // Otherwise macOS may show another key, one that is easier to type on this keyboard. The window knows only these.
            item.setAllowsAutomaticKeyEquivalentLocalization(false);
            item.setAllowsAutomaticKeyEquivalentMirroring(false);
        }
        Keys::Told(keys) if item.respondsToSelector(sel!(setBadge:)) => {
            let badge = NSMenuItemBadge::initWithString(NSMenuItemBadge::alloc(), &NSString::from_str(&keys));
            item.setBadge(Some(&badge));
        }
        Keys::None | Keys::Told(_) => {}
    }
}

define_class!(
    // SAFETY: NSMenu may have subclasses, and this has no Drop.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[name = "SofyaMenuBar"]
    struct Bar;

    impl Bar {
        /// macOS asks this about each key with Command before a window gets it.
        #[unsafe(method(performKeyEquivalent:))]
        fn takes(&self, event: &NSEvent) -> bool {
            let app = NSApplication::sharedApplication(self.mtm());
            IS_HELD.store(event.isARepeat(), Relaxed);
            let taken = if event.modifierFlags().contains(Flags::Command) && is_in_window(&app) {
                let own = self.itemAtIndex(0).and_then(|own| own.submenu());
                own.is_some_and(|own| own.performKeyEquivalent(event))
            } else {
                // SAFETY: the method that this one replaces, with the same argument.
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            };
            IS_HELD.store(false, Relaxed);
            taken
        }
    }
);

impl Bar {
    fn new(main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(());
        // SAFETY: how any menu begins.
        unsafe { msg_send![super(this), init] }
    }
}

type Tell = Box<dyn Fn(usize, bool)>;

struct Choosing {
    tell: Tell,
    /// What each item needs.
    needs: OnceCell<Vec<Needs>>,
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SofyaChooser"]
    #[ivars = Choosing]
    struct Chooser;

    // SAFETY: it has no rules either.
    unsafe impl NSObjectProtocol for Chooser {}

    impl Chooser {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            if !IS_HELD.load(Relaxed)
                && let Ok(place) = item.tag().try_into()
            {
                (self.ivars().tell)(place, is_in_window(&self.app()));
            }
        }

        /// Whether the item can be chosen now. macOS asks as a menu opens, and for a key.
        #[unsafe(method(validateMenuItem:))]
        fn allows(&self, item: &NSMenuItem) -> bool {
            let place = usize::try_from(item.tag()).ok();
            let needs = place.and_then(|place| self.ivars().needs.get()?.get(place).copied());
            let is_idle = place.is_some_and(|place| IDLE.with_borrow(|idle| idle.contains(&place)));
            let app = self.app();
            !crate::is_asking()
                && !is_idle
                && needs.is_some_and(|needs| match needs {
                    Needs::Nothing => true,
                    Needs::Any => app.keyWindow().is_some(),
                    Needs::Window => is_in_window(&app),
                })
        }
    }
);

impl Chooser {
    fn new(main: MainThreadMarker, tell: Tell) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Choosing { tell, needs: OnceCell::new() });
        // SAFETY: how any NSObject begins.
        unsafe { msg_send![super(this), init] }
    }

    fn app(&self) -> Retained<NSApplication> {
        NSApplication::sharedApplication(self.mtm())
    }
}
