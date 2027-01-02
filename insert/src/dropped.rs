//! What is dragged into a window, or pasted. winit 0.30 only takes files, by their paths. This also takes text and
//! addresses, and handles all of it as Ghostty 1.4.0 does in `NSPasteboard+Extension.swift` and `Ghostty.Shell.swift`.
//! Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

use std::{
    cell::RefCell,
    fmt::Write as _,
    mem,
    path::{Path, PathBuf},
    ptr,
    rc::Rc,
    sync::OnceLock,
};

use objc2::{
    ffi, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSDragOperation, NSPasteboard, NSPasteboardItem, NSPasteboardType,
    NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF, NSView,
};
use objc2_foundation::{NSArray, NSDictionary, NSPoint, NSString, NSURL};

/// One of the things that are dragged or pasted together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    File(PathBuf),
    /// Any other text, or an address.
    Text(String),
}

type Tell = Rc<dyn Fn(Vec<Piece>, [f64; 2])>;

thread_local! {
    static TAKERS: RefCell<Vec<(Weak<NSView>, Tell)>> = const { RefCell::new(vec![]) };
}

/// Calls `tell` with what is dropped on `view`, which has to be winit's, and with how far that is from its left and its
/// top. False if this fails.
#[must_use]
pub fn take_drops(view: &Retained<NSView>, tell: impl Fn(Vec<Piece>, [f64; 2]) + 'static) -> bool {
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

/// What Command V pastes. Empty if the clipboard has neither files nor text, as with a picture.
///
/// A file that was copied in the Finder comes with its name as text. Only the file counts, since the name alone leads
/// nowhere.
#[must_use]
pub fn copied() -> Vec<Piece> {
    contents(&NSPasteboard::generalPasteboard())
}

/// The picture in the clipboard, as a PNG.
#[must_use]
pub fn copied_picture() -> Option<Vec<u8>> {
    picture(&NSPasteboard::generalPasteboard())
}

/// What to type for these: the paths of files, quoted for a shell, and any other text as it is.
#[must_use]
pub fn typed(pieces: &[Piece]) -> String {
    let texts: Vec<_> = pieces
        .iter()
        .map(|piece| match piece {
            Piece::File(path) => escaped(path),
            Piece::Text(text) => text.clone(),
        })
        .collect();
    texts.join(" ")
}

/// False if macOS doesn't take it.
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
    // SAFETY: a constant of the system.
    let file = unsafe { NSPasteboardTypeFileURL };
    // SAFETY: as above.
    let text = unsafe { NSPasteboardTypeString };
    [file, text]
}

fn add(view: &NSView) -> bool {
    let class = ptr::from_ref(AsRef::<AnyObject>::as_ref(view).class()).cast_mut();
    let enter: extern "C-unwind" fn(&NSView, Sel, &AnyObject) -> NSDragOperation = enter;
    // SAFETY: a function's address. The caller gives it its type back, by the text below.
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

/// No check of the type is needed: the system only asks for those that the view registered.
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
    let pieces = contents(&board);
    let Some(tell) = tell.filter(|_| !pieces.is_empty()) else { return Bool::NO };
    // SAFETY: as above, and it returns a point of the window.
    let at: NSPoint = unsafe { msg_send![drag, draggingLocation] };
    let at = view.convertPoint_fromView(at, None); // winit's view counts from the top
    tell(pieces, [at.x, at.y]);
    Bool::YES
}

fn contents(board: &NSPasteboard) -> Vec<Piece> {
    board.pasteboardItems().map_or_default(|items| items.iter().filter_map(|item| content(&item)).collect())
}

/// Programs that open pictures know PNG, but few know TIFF, which is all that some apps copy.
fn picture(board: &NSPasteboard) -> Option<Vec<u8>> {
    // SAFETY: a constant of the system.
    let png = unsafe { NSPasteboardTypePNG };
    if let Some(png) = board.dataForType(png) {
        return Some(png.to_vec());
    }
    // SAFETY: as above.
    let tiff = unsafe { NSPasteboardTypeTIFF };
    let picture = NSBitmapImageRep::imageRepWithData(&*board.dataForType(tiff)?)?;
    // SAFETY: it takes no properties, so none has the wrong type.
    let png = unsafe { picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
    png.map(|png| png.to_vec())
}

fn content(item: &NSPasteboardItem) -> Option<Piece> {
    let [file, text] = types();
    // The Finder gives the number of a file, and `path` turns that into its path.
    let file = item.stringForType(file).and_then(|address| NSURL::URLWithString(&address));
    let path = file.filter(|address| address.isFileURL()).and_then(|address| address.path());
    path.map(|path| Piece::File(path.to_string().into()))
        .or_else(|| item.stringForType(text).map(|text| Piece::Text(text.to_string())))
}

/// The path as somebody would type it, with a backslash before each character that means something to a shell. A path
/// may have a line break, which could run the line, or other control codes, which a paste drops. Then it goes in
/// `$'…'`, where they're written as escapes.
fn escaped(path: &Path) -> String {
    let path = path.to_string_lossy(); // macOS only has paths that are valid text
    let mut out = String::with_capacity(path.len());
    if path.contains(char::is_control) {
        out.push_str("$'");
        for character in path.chars() {
            match character {
                '\\' => out.push_str("\\\\"),
                // Never a quote in there: a shell without `$'…'`, such as an older dash, would take it for the end.
                '\'' => out.push_str("\\047"),
                character if character.is_control() => {
                    for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                        let _ = write!(out, "\\{byte:03o}"); // writing to a String can't fail
                    }
                }
                character => out.push(character),
            }
        }
        out.push('\'');
    } else {
        for character in path.chars() {
            if "\\ ()[]{}<>\"'`!#$&;|*?~=^".contains(character) {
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
        ops::Deref,
        process::{self, Command},
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU32, Ordering},
        },
    };

    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::NSPasteboardTypeURL;
    use objc2_foundation::NSData;

    use super::*;

    /// The app only uses clipboards on its main thread. If two threads use them at once, macOS sometimes fails.
    static CLIPBOARDS: Mutex<()> = Mutex::new(());

    /// macOS keeps a named clipboard until somebody releases it, and goes through all of them each time any app ends.
    struct Clipboard(Retained<NSPasteboard>);

    impl Drop for Clipboard {
        fn drop(&mut self) {
            // SAFETY: it takes nothing, and returns nothing.
            unsafe { msg_send![&self.0, releaseGlobally] }
        }
    }

    impl Deref for Clipboard {
        type Target = NSPasteboard;

        fn deref(&self) -> &NSPasteboard {
            &self.0
        }
    }

    /// A clipboard that no other process has. `pasteboardWithUniqueName` makes the name from the time, so two processes
    /// that ask at the same instant get the same one.
    fn own_clipboard() -> Clipboard {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("sofya-insert-{}-{}", process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        Clipboard(NSPasteboard::pasteboardWithName(&NSString::from_str(&name)))
    }

    /// What is typed for a clipboard with these items, each with its types and texts.
    fn pasted(items: &[&[(&NSPasteboardType, &str)]]) -> Option<String> {
        let _turn = CLIPBOARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let board = own_clipboard();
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
        let pieces = contents(&board);
        (!pieces.is_empty()).then(|| typed(&pieces))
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

    /// A page could make its reader copy or drag such a text, and in a tab of another machine the file would be sent
    /// there.
    #[test]
    fn a_text_that_reads_as_the_address_of_a_file_is_a_text() {
        let [_, text] = types();
        let address = "file:///x/secret";
        // SAFETY: a constant of the system.
        let url = unsafe { NSPasteboardTypeURL };
        assert_eq!(pasted(&[&[(text, address)]]).as_deref(), Some(address));
        assert_eq!(pasted(&[&[(url, address), (text, address)]]).as_deref(), Some(address));
        assert_eq!(pasted(&[&[(url, address)]]), None);
    }

    #[test]
    fn what_is_copied_is_all_that_there_is_to_paste() {
        let _turn = CLIPBOARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let board = own_clipboard();
        for text in ["one", "", "two\nlines, é and 👋"] {
            assert!(write(&board, text));
            assert_eq!(contents(&board), [Piece::Text(text.into())]);
            assert_eq!(picture(&board), None);
        }
    }

    #[test]
    fn a_picture_is_a_png_whatever_the_app_that_copied_it_knows() {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
        // A TIFF with a single gray pixel.
        let mut tiff = b"II*\0\x08\0\0\0\x08\0".to_vec();
        for (tag, kind, value) in [
            (256_u16, 3_u16, 1_u32),
            (257, 3, 1),
            (258, 3, 8),
            (259, 3, 1),
            (262, 3, 1),
            (273, 4, 110),
            (278, 3, 1),
            (279, 4, 1),
        ] {
            tiff.extend([tag.to_le_bytes(), kind.to_le_bytes()].concat());
            tiff.extend([1_u32.to_le_bytes(), value.to_le_bytes()].concat());
        }
        tiff.extend([0, 0, 0, 0, 0x80]);
        let _turn = CLIPBOARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let board = own_clipboard();
        // SAFETY: constants of the system.
        let [png, other] = unsafe { [NSPasteboardTypePNG, NSPasteboardTypeTIFF] };
        board.clearContents();
        assert!(board.setData_forType(Some(&NSData::with_bytes(&tiff)), other));
        assert_eq!(contents(&board), []);
        assert!(picture(&board).unwrap().starts_with(PNG));
        assert!(board.setData_forType(Some(&NSData::with_bytes(b"as it came")), png));
        assert_eq!(picture(&board).unwrap(), b"as it came");
    }

    #[test]
    fn a_plain_path_stays_as_it_is_and_the_others_get_backslashes() {
        assert_eq!(escaped(Path::new("/tmp/a-b_c.1/atenção.png")), "/tmp/a-b_c.1/atenção.png");
        assert_eq!(escaped(Path::new("/tmp/my cat's (1).png")), "/tmp/my\\ cat\\'s\\ \\(1\\).png");
        assert_eq!(escaped(Path::new("/tmp/a\nb")), "$'/tmp/a\\012b'");
    }

    /// dash and other shells without `$'…'` read it as `$` and a text in single quotes, which the first quote ends:
    /// a name such as `a<line break>';id;#` ran `id` there. And with zsh's `EXTENDED_GLOB`, `^x` is every file but `x`.
    #[test]
    fn a_name_ends_no_quote_and_is_no_pattern() {
        assert_eq!(escaped(Path::new("/t/a\n';id;#")), "$'/t/a\\012\\047;id;#'");
        assert_eq!(escaped(Path::new("/t/^x ~a =b")), "/t/\\^x\\ \\~a\\ \\=b");
        let line = escaped(Path::new("/nowhere/^x"));
        let output = Command::new("/bin/zsh").args(["-o", "extendedglob", "-c", &format!("printf %s {line}")]).output();
        assert_eq!(String::from_utf8_lossy(&output.expect("a shell").stdout), "/nowhere/^x");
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
                let line = escaped(Path::new(path));
                assert!(!line.contains(char::is_control), "{line}");
                let output = Command::new(shell).args(["-c", &format!("printf %s {line}")]).output();
                let output = output.expect("a shell").stdout;
                assert_eq!(String::from_utf8_lossy(&output), path, "{shell}: {line}");
            }
        }
    }
}
