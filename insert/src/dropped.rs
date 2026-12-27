//! What is dragged into a window, or pasted. winit 0.30 takes files alone, by their paths; this takes text and
//! addresses too, and does with all of it what Ghostty 1.4.0 does in
//! `NSPasteboard+Extension.swift` and `Ghostty.Shell.swift`.
//! Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

use std::{cell::RefCell, fmt::Write as _, mem, ptr, rc::Rc, sync::OnceLock};

use objc2::{
    ffi, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{
    NSDragOperation, NSPasteboard, NSPasteboardItem, NSPasteboardType, NSPasteboardTypeFileURL, NSPasteboardTypeString,
    NSView,
};
use objc2_foundation::{NSArray, NSString, NSURL};

type Tell = Rc<dyn Fn(String)>;

thread_local! {
    /// Whom to tell, for each view.
    static TAKERS: RefCell<Vec<(Weak<NSView>, Tell)>> = const { RefCell::new(vec![]) };
}

/// Calls `tell` with what is dropped on `view`, which winit put in a window: the paths of files as
/// a shell wants them, and any other text as it is. False when that can't be arranged.
#[must_use]
pub fn take_drops(view: &Retained<NSView>, tell: impl Fn(String) + 'static) -> bool {
    static ADDED: OnceLock<bool> = OnceLock::new();
    if !*ADDED.get_or_init(|| add(view)) {
        return false;
    }
    TAKERS.with_borrow_mut(|takers| {
        takers.retain(|(view, _)| view.load().is_some());
        takers.push((Weak::from_retained(view), Rc::new(tell)));
    });
    let [file, text] = types();
    view.registerForDraggedTypes(&NSArray::from_slice(&[file, text]));
    true
}

/// The clipboard's text, as Command V pastes it: as with what is dropped, a file is its path. With one copied
/// in the Finder comes its name, as text, which leads nowhere.
#[must_use]
pub fn copied() -> Option<String> {
    contents(&NSPasteboard::generalPasteboard())
}

/// Puts this text in the clipboard, in place of what was there. False when macOS doesn't take it.
#[must_use]
pub fn copy(text: &str) -> bool {
    write(&NSPasteboard::generalPasteboard(), text)
}

fn write(board: &NSPasteboard, text: &str) -> bool {
    let [_, kind] = types();
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), kind)
}

fn types() -> [&'static NSPasteboardType; 2] {
    // SAFETY: a constant of the system's.
    let file = unsafe { NSPasteboardTypeFileURL };
    // SAFETY: as above.
    let text = unsafe { NSPasteboardTypeString };
    [file, text]
}

fn add(view: &NSView) -> bool {
    let class = ptr::from_ref(AsRef::<AnyObject>::as_ref(view).class()).cast_mut();
    let enter: extern "C-unwind" fn(&NSView, Sel, &AnyObject) -> NSDragOperation = enter;
    // SAFETY: a function's address. Whoever calls it gives it the type back, as the text below says.
    let enter: Imp = unsafe { mem::transmute(enter) };
    // SAFETY: the class lives as long as the program. The text is the type of `enter`: it returns
    // an NSUInteger (Q), and takes an object (@), the selector (:) and another object (@).
    let entered = unsafe { ffi::class_addMethod(class, sel!(draggingEntered:), enter, c"Q@:@".as_ptr()) };
    let perform: extern "C-unwind" fn(&NSView, Sel, &AnyObject) -> Bool = perform;
    // SAFETY: as above.
    let perform: Imp = unsafe { mem::transmute(perform) };
    // SAFETY: as above, and it returns a BOOL, which is a bool (B) or a signed char (c).
    let performed = unsafe {
        let types = if cfg!(target_arch = "aarch64") { c"B@:@" } else { c"c@:@" };
        ffi::class_addMethod(class, sel!(performDragOperation:), perform, types.as_ptr())
    };
    entered.as_bool() && performed.as_bool()
}

/// The system asks only about the types that the view registered for.
const extern "C-unwind" fn enter(_: &NSView, _: Sel, _: &AnyObject) -> NSDragOperation {
    NSDragOperation::Copy // the arrow gets a plus sign
}

extern "C-unwind" fn perform(view: &NSView, _: Sel, drag: &AnyObject) -> Bool {
    // SAFETY: what is dragged is an NSDraggingInfo, and this is a method of it.
    let board: Retained<NSPasteboard> = unsafe { msg_send![drag, draggingPasteboard] };
    let tell = TAKERS.with_borrow(|takers| {
        let is_this = |other: &Weak<NSView>| other.load().is_some_and(|other| ptr::eq(&raw const *other, view));
        takers.iter().find(|(other, _)| is_this(other)).map(|(_, tell)| Rc::clone(tell))
    });
    let (Some(tell), Some(text)) = (tell, contents(&board)) else { return Bool::NO };
    tell(text);
    Bool::YES
}

/// None when nothing in it is a file or text, as an image can be.
fn contents(board: &NSPasteboard) -> Option<String> {
    let texts: Vec<_> = board.pasteboardItems()?.iter().filter_map(|item| content(&item)).collect();
    (!texts.is_empty()).then(|| texts.join(" "))
}

fn content(item: &NSPasteboardItem) -> Option<String> {
    let [file, text] = types();
    // The Finder names a file by a number, and `path` finds where it is.
    let file = item.stringForType(file).and_then(|address| NSURL::URLWithString(&address));
    let path = file.filter(|address| address.isFileURL()).and_then(|address| address.path());
    path.map(|path| escaped(&path.to_string())).or_else(|| item.stringForType(text).map(|text| text.to_string()))
}

/// The path as someone would type it, a backslash before each character that means something to a
/// shell. A path may have a line break, which could run what is on the line, and other control
/// codes, which a paste leaves out. Then it goes in `$'…'`, where they can be written with letters.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    if path.contains(char::is_control) {
        out.push_str("$'");
        for character in path.chars() {
            match character {
                '\\' | '\'' => out.extend(['\\', character]),
                character if character.is_control() => {
                    for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                        let _ = write!(out, "\\{byte:03o}"); // a String takes anything
                    }
                }
                character => out.push(character),
            }
        }
        out.push('\'');
    } else {
        for character in path.chars() {
            if "\\ ()[]{}<>\"'`!#$&;|*?".contains(character) {
                out.push('\\');
            }
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::{
        process::Command,
        sync::{Mutex, PoisonError},
    };

    use objc2::runtime::ProtocolObject;

    use super::*;

    /// The app only uses clipboards on its main thread, and two threads at once make macOS fail now and then.
    static CLIPBOARDS: Mutex<()> = Mutex::new(());

    /// A clipboard of its own, with what each item is, and the text for it.
    fn pasted(items: &[&[(&NSPasteboardType, &str)]]) -> Option<String> {
        let _turn = CLIPBOARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let board = NSPasteboard::pasteboardWithUniqueName();
        let items: Vec<_> = items
            .iter()
            .map(|kinds| {
                let item = NSPasteboardItem::new();
                for (kind, text) in *kinds {
                    assert!(item.setString_forType(&NSString::from_str(text), kind));
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
        contents(&board)
    }

    #[test]
    fn a_file_from_the_finder_is_its_path_and_not_its_name() {
        let [file, text] = types();
        let copied: [&[_]; 2] =
            [&[(text, "a b.png"), (file, "file:///x/a%20b.png")], &[(file, "file:///x/c"), (text, "c")]];
        assert_eq!(pasted(&copied).as_deref(), Some("/x/a\\ b.png /x/c"));
        assert_eq!(pasted(&[&[(text, "two\nlines, a b")]]).as_deref(), Some("two\nlines, a b"));
        assert_eq!(pasted(&[&[(&NSString::from_str("public.png"), "a picture")]]), None);
    }

    #[test]
    fn what_is_copied_is_all_that_there_is_to_paste() {
        let _turn = CLIPBOARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let board = NSPasteboard::pasteboardWithUniqueName();
        for text in ["one", "", "two\nlines, é and 👋"] {
            assert!(write(&board, text));
            assert_eq!(contents(&board).as_deref(), Some(text));
        }
    }

    #[test]
    fn a_plain_path_stays_as_it_is_and_the_others_get_backslashes() {
        assert_eq!(escaped("/tmp/a-b_c.1/atenção.png"), "/tmp/a-b_c.1/atenção.png");
        assert_eq!(escaped("/tmp/my cat's (1).png"), "/tmp/my\\ cat\\'s\\ \\(1\\).png");
        assert_eq!(escaped("/tmp/a\nb"), "$'/tmp/a\\012b'");
    }

    #[test]
    fn a_shell_reads_back_the_same_path_and_runs_nothing() {
        let hard = [
            "/t/a b",
            "/t/it's",
            "/t/\"q\"",
            "/t/$HOME `id` $(id)",
            "/t/a;b&c|d",
            "/t/*?[x]{a,b}",
            "/t/!!#~",
            "/t/\\n",
            "/t/cafe\u{301}",
            "/t/🔪",
            "/t/a\nid\n",
            "/t/it's\ta\\\u{1b}[31m",
            "/t/\u{85}x",
        ];
        for shell in ["/bin/zsh", "/bin/bash"] {
            for path in hard {
                let line = escaped(path);
                assert!(!line.contains(char::is_control), "{line}");
                let output = Command::new(shell).args(["-c", &format!("printf %s {line}")]).output();
                let output = output.expect("a shell").stdout;
                assert_eq!(String::from_utf8_lossy(&output), path, "{shell}: {line}");
            }
        }
    }
}
