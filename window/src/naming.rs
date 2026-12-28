//! A name that somebody types for a session or for a window of it: what a key does to it, what the bar says
//! meanwhile, and whether it can be. The bar is the one of `search.rs`.

use std::io;

use sofya_panes::{List, free_session, name_after};
use winit::keyboard::{Key, ModifiersState};

use crate::{
    search::{Search, Shown, Wanted},
    tab::{Tab, one_line},
    view::View,
};

/// A name that is being typed.
pub struct Naming {
    /// Of the session, and not of the window.
    session: bool,
    field: Search,
    /// Why it can't be that.
    wrong: Option<&'static str>,
}

/// What becomes of a name with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fared {
    /// It's still being typed.
    Typed,
    /// It's in the list.
    Given,
    Dropped,
}

impl Naming {
    pub fn begin(session: bool, tab: &Tab) -> Self {
        let mut field = Search::default();
        let session_name = if tab.is_plain() { "" } else { &tab.session };
        field.set(if session { session_name } else { &tab.view().pane.name });
        Self { session, field, wrong: None }
    }

    /// The next letter takes the place of what's there.
    pub const fn select(&mut self) {
        self.field.focus();
    }

    pub fn insert(&mut self, text: &str) {
        self.field.insert(text);
    }

    /// `typed` is what the key types, and `tab` the one whose name it is.
    pub fn press(
        &mut self,
        key: &Key,
        typed: Option<&str>,
        modifiers: ModifiersState,
        tab: &Tab,
        list: &List,
    ) -> Fared {
        match self.field.press(key, typed, modifiers) {
            Wanted::Nothing => {}
            Wanted::Search => self.wrong = None,
            Wanted::Seek(_) => {
                self.finish(tab, list);
                if self.wrong.is_none() {
                    return Fared::Given;
                }
            }
            Wanted::Close => return Fared::Dropped,
        }
        Fared::Typed
    }

    /// Gives the name that was typed. With an empty one it has none.
    fn finish(&mut self, tab: &Tab, list: &List) {
        let name = one_line(self.field.text());
        let renamed = if self.session {
            name_session(&name, tab, list)
        } else {
            list.edit(tab.view().pane.number, |pane| pane.name = name).map(|there| {
                // One that ended has no name to keep.
                (!there && list.is_damaged(tab.view().pane.number)).then_some("can't be read")
            })
        };
        self.wrong = renamed.unwrap_or_else(|error| {
            eprintln!("the name was not written down: {error}");
            Some("failed")
        });
    }

    /// What the bar says meanwhile. `composing` is what an input method has yet to finish.
    pub fn shown(&self, composing: &str, view: &View) -> Shown {
        let (hint, what) = if self.session { ("no name".into(), "session") } else { (view.what_runs(), "window") };
        Shown::naming(&self.field, composing, &hint, self.wrong.unwrap_or(what))
    }
}

/// Returns what's wrong with it.
fn name_session(name: &str, tab: &Tab, list: &List) -> io::Result<Option<&'static str>> {
    let old = &tab.session;
    if name != old {
        list.free_name(name)?;
    }
    let panes = list.read()?;
    if name.is_empty() {
        let others: Vec<_> = panes.iter().filter(|pane| pane.session != *old).cloned().collect();
        let automatic = free_session(&name_after(tab.view().pane.folder.as_deref()), &others);
        return Ok(list.unname_session(old, &automatic)?.err().map(|_| "taken"));
    }
    let taken = name != old && panes.iter().any(|pane| pane.session == name);
    Ok(list.rename_session(old, name)?.err().map(|_| if taken { "taken" } else { "not a name" }))
}

#[cfg(test)]
mod tests {
    use sofya_panes::Pane;
    use winit::keyboard::NamedKey;

    use super::*;
    use crate::{folder::Folder, saved::SavedTab};

    const NONE: ModifiersState = ModifiersState::empty();

    /// Two sessions in a list, the first of which nobody named.
    fn list(folder: &Folder) -> List {
        let list = List::at(folder).unwrap();
        for (session, automatic) in [("home", Some("home".into())), ("garden", None)] {
            let pane = Pane { session: session.into(), automatic, folder: Some("/me/home".into()), ..Pane::default() };
            list.add(|_| Ok::<_, io::Error>(pane)).unwrap();
        }
        list
    }

    fn tab(list: &List, session: &str) -> Tab {
        Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &list.read().unwrap()).unwrap()
    }

    /// Types this in the place of what's there, and Enter.
    fn give(naming: &mut Naming, name: &str, tab: &Tab, list: &List) -> Fared {
        naming.press(&Key::Named(NamedKey::Backspace), None, ModifiersState::SUPER, tab, list);
        naming.insert(name);
        naming.press(&Key::Named(NamedKey::Enter), Some("\r"), NONE, tab, list)
    }

    #[test]
    fn a_session_gets_a_name_that_no_other_has_and_the_bar_says_why_not() {
        let folder = Folder::new();
        let list = list(&folder);
        let home = tab(&list, "home");
        let mut naming = Naming::begin(true, &home);
        let says = |naming: &Naming| naming.shown("", home.view());
        assert_eq!(says(&naming), Shown::naming(&naming.field, "", "no name", "session"));
        assert_eq!(naming.field.text(), "", "nobody gave it the one that it has");
        for (name, wrong) in [("garden", "taken"), ("a:b", "not a name")] {
            assert_eq!(give(&mut naming, name, &home, &list), Fared::Typed);
            assert_eq!(says(&naming), Shown::naming(&naming.field, "", "no name", wrong));
        }
        naming.press(&Key::Character("c".into()), Some("c"), NONE, &home, &list);
        assert_eq!(naming.wrong, None, "until it's another");
        assert_eq!(give(&mut naming, "work", &home, &list), Fared::Given);
        let work = tab(&list, "work");
        let mut naming = Naming::begin(true, &work);
        assert_eq!((work.is_plain(), naming.field.text()), (false, "work"));
        assert_eq!(give(&mut naming, "", &work, &list), Fared::Given);
        assert!(tab(&list, "home").is_plain(), "without one it's called by its folder");
    }

    #[test]
    fn a_window_gets_any_name_or_none() {
        let folder = Folder::new();
        let list = list(&folder);
        let name = || tab(&list, "garden").view().pane.name.clone();
        for wanted in ["a:b", "garden", ""] {
            let garden = tab(&list, "garden");
            let mut naming = Naming::begin(false, &garden);
            assert_eq!(naming.field.text(), garden.view().pane.name);
            assert_eq!(give(&mut naming, wanted, &garden, &list), Fared::Given);
            assert_eq!(name(), wanted);
        }
        let garden = tab(&list, "garden");
        let mut naming = Naming::begin(false, &garden);
        naming.insert("other");
        let escape = Key::Named(NamedKey::Escape);
        assert_eq!(naming.press(&escape, Some("\u{1b}"), NONE, &garden, &list), Fared::Dropped);
        assert_eq!(name(), "");
    }
}
