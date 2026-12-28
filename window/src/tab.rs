//! A tab: a session, and the window of it that shows.

use std::sync::atomic::{AtomicU64, Ordering};

use sofya_panes::{List, Pane, session};
use winit::window::WindowId;

use crate::{
    door::{Ask, Caller},
    keys::Shortcut,
    link::News,
    saved::SavedTab,
    view::View,
};

/// In characters: no screen shows more of a title.
const LONGEST: usize = 256;

/// An event for the app from outside its windows, sent through winit's event loop.
#[derive(Debug)]
pub enum AppEvent {
    /// By the server at the other end of this link.
    Link(u64, News),
    /// Something changed in the list, or a server started or ended.
    Listed,
    /// The app was opened again, as by a click in the Dock.
    Opened,
    /// With no window to take the key.
    Pressed(Shortcut),
    /// The user clicked on what a program in this pane had to say.
    Called(String),
    /// By another `sofya`, which waits for the answer.
    Asked(Ask, Caller),
    /// The user dragged this into the window.
    Dropped(WindowId, String),
}

/// In this app no other tab shows its session.
pub struct Tab {
    /// No other tab ever has it.
    pub id: u64,
    pub session: String,
    /// Those of the session, in order. Never empty, but when the last one ends: then the tab goes too.
    pub views: Vec<View>,
    /// The one that shows when the tab does.
    pub front: usize,
}

impl Tab {
    /// None if there's no such session.
    pub fn new(SavedTab { session: name, pane }: &SavedTab, panes: &[Pane]) -> Option<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let views: Vec<_> = session(panes, name).cloned().map(View::new).collect();
        let front = views.iter().position(|view| view.pane.number == *pane).unwrap_or(0);
        (!views.is_empty()).then(|| Self { id, session: name.clone(), views, front })
    }

    pub fn view(&self) -> &View {
        &self.views[self.front]
    }

    pub fn view_mut(&mut self) -> &mut View {
        &mut self.views[self.front]
    }

    pub fn saved(&self) -> SavedTab {
        SavedTab { session: self.session.clone(), pane: self.view().pane.number }
    }

    /// Follows the list. `is_there` tells of a pane that isn't in `panes`, since one that can't be read is no
    /// reason to close it. False if another window shows now, because the one that did ended.
    pub fn follow(&mut self, panes: &[Pane], is_there: impl Fn(u32) -> bool) -> bool {
        let front = self.views.get(self.front).map(|view| view.pane.number);
        // The session may have another name by now, which its windows know.
        let known = |view: &View| panes.iter().find(|pane| pane.number == view.pane.number);
        let named = self.views.get(self.front).and_then(known).or_else(|| self.views.iter().find_map(known));
        if let Some(pane) = named {
            self.session.clone_from(&pane.session);
        }
        let mut before = std::mem::take(&mut self.views);
        for pane in session(panes, &self.session) {
            let view = before.iter().position(|view| view.pane.number == pane.number).map(|at| before.remove(at));
            let mut view = view.unwrap_or_else(|| View::new(pane.clone()));
            view.pane = pane.clone();
            self.views.push(view);
        }
        self.views.extend(before.into_iter().filter(|view| is_there(view.pane.number)));
        self.views.sort_by_key(|view| (view.pane.order, view.pane.number));
        let place = self.views.iter().position(|view| Some(view.pane.number) == front);
        self.front = place.unwrap_or_else(|| self.next_after(None));
        place.is_some()
    }

    /// Which one to go to when this one ends or sleeps: the last that somebody was in, awake ones first.
    pub fn next_after(&self, gone: Option<usize>) -> usize {
        let others = self.views.iter().enumerate().filter(|(index, _)| Some(*index) != gone);
        others.max_by_key(|(_, view)| (view.is_awake(), view.pane.visited)).map_or(0, |(index, _)| index)
    }

    /// The one that somebody was in before the one in front.
    pub fn last(&self) -> usize {
        let others = self.views.iter().enumerate().filter(|(index, _)| *index != self.front);
        others.max_by_key(|(_, view)| view.pane.visited).map_or(self.front, |(index, _)| index)
    }

    /// Takes up links to the windows that are awake, to hear how they are.
    pub fn listen(&mut self, list: &List, tell: impl Fn(AppEvent) + Clone + Send + 'static) {
        for view in &mut self.views {
            let tell = tell.clone();
            if let Err(error) = view.find(list, move |id, news| tell(AppEvent::Link(id, news))) {
                eprintln!("%{} can't be heard: {error}", view.pane.number);
            }
        }
    }

    pub fn has(&self, pane: u32) -> bool {
        self.views.iter().any(|view| view.pane.number == pane)
    }

    pub fn rang(&self) -> bool {
        self.views.iter().any(|view| view.rang)
    }

    /// The session and this Mac, or what a program that has windows of its own calls itself: it knows better
    /// where its user is.
    pub fn label(&self, host: &str) -> String {
        let view = self.view();
        let title = view.own_title().filter(|_| view.has_its_own_windows());
        title.map_or_else(|| format!("{} · {host}", self.session), Into::into)
    }
}

/// A program may write anything in a title, and what it shows may come from anywhere. This leaves
/// what can be read in a line, in the order it was written.
pub fn one_line(title: &str) -> String {
    let hidden = |character: &char| {
        // The last ones turn the direction of the text around, or take no room.
        character.is_control() && !character.is_whitespace()
            || matches!(character, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let shown: String = title.chars().filter(|character| !hidden(character)).take(LONGEST).collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use sofya_wire::Status;

    use super::*;

    fn pane(number: u32, session: &str, visited: u64) -> Pane {
        Pane { number, session: session.into(), order: number, visited, ..Pane::default() }
    }

    fn tab(panes: &[Pane], front: u32) -> Tab {
        Tab::new(&SavedTab { session: "a".into(), pane: front }, panes).unwrap()
    }

    fn numbers(tab: &Tab) -> Vec<u32> {
        tab.views.iter().map(|view| view.pane.number).collect()
    }

    /// Without a server, as far as the tab can tell.
    fn wake(view: &mut View) -> UnixStream {
        let (stream, server) = UnixStream::pair().unwrap();
        view.link_to(stream, |_| ());
        server
    }

    #[test]
    fn a_tab_follows_its_session_through_the_list() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "b", 9)];
        let mut tab = tab(&panes, 2);
        assert_eq!((numbers(&tab), tab.front), (vec![1, 2], 1));
        let more = [pane(1, "a", 3), pane(2, "a", 1), pane(4, "a", 0)];
        assert!(tab.follow(&more, |_| false));
        assert_eq!((numbers(&tab), tab.front), (vec![1, 2, 4], 1));
        let renamed = more.map(|pane| Pane { session: "c".into(), ..pane });
        assert!(tab.follow(&renamed, |_| false));
        assert_eq!((tab.session.as_str(), numbers(&tab)), ("c", vec![1, 2, 4]));
        assert!(!tab.follow(&[renamed[0].clone(), renamed[2].clone()], |_| false), "the one in front ended");
        assert_eq!((numbers(&tab), tab.front), (vec![1, 4], 0), "the last where somebody was");
        assert!(!tab.follow(&[], |_| false));
        assert_eq!(numbers(&tab), [0; 0]);
    }

    #[test]
    fn a_window_whose_file_cannot_be_read_stays_in_its_place() {
        let panes = [pane(1, "a", 3), pane(2, "a", 1), pane(3, "a", 2)];
        let mut tab = tab(&panes, 2);
        assert!(tab.follow(&[panes[0].clone(), panes[2].clone()], |number| number == 2));
        assert_eq!((numbers(&tab), tab.front), (vec![1, 2, 3], 1));
        assert!(tab.follow(&[], |_| true));
        assert_eq!((numbers(&tab), tab.session.as_str()), (vec![1, 2, 3], "a"));
    }

    /// Each server is a process and a shell, and most windows only wait for the day they're needed.
    #[test]
    fn tabs_open_with_all_their_windows_asleep() {
        let state = std::env::temp_dir().join(format!("sofya-tabs-{}", std::process::id()));
        let list = List::at(&state).unwrap();
        for turn in 0..77 {
            let pane = Pane { session: format!("s{}", turn % 31), ..Pane::default() };
            list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap();
        }
        let panes = list.read().unwrap();
        for session in sofya_panes::sessions(&panes) {
            let mut tab = Tab::new(&SavedTab { session: session.into(), pane: 0 }, &panes).unwrap();
            tab.listen(&list, |_| ());
            assert!(tab.follow(&panes, |_| false) && !tab.views.iter().any(View::is_awake));
        }
        assert_eq!(std::fs::read_dir(list.folder()).unwrap().count(), 77, "no server left a lock");
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn after_one_that_ends_comes_one_that_is_awake() {
        let panes = [pane(1, "a", 9), pane(2, "a", 1), pane(3, "a", 2), pane(4, "a", 10)];
        let mut tab = tab(&panes, 4);
        assert_eq!((tab.next_after(Some(3)), tab.last()), (0, 0), "they all sleep");
        let _servers = [1, 2].map(|index| wake(&mut tab.views[index]));
        assert_eq!(tab.next_after(Some(3)), 2);
        assert_eq!(tab.last(), 0, "that's where its user was, awake or not");
        let mut alone = Tab::new(&SavedTab { session: "a".into(), pane: 1 }, &panes[..1]).unwrap();
        assert_eq!((alone.next_after(Some(0)), alone.last()), (0, 0));
        assert!(!alone.view_mut().rang);
    }

    #[test]
    fn a_tab_has_the_name_of_its_session_unless_a_tmux_or_an_ssh_knows_better() {
        let mut tab = tab(&[pane(1, "a", 0)], 1);
        let _server = wake(tab.view_mut());
        let status = |program: &str, title: &str| Status {
            programs: vec![program.into()],
            title: title.into(),
            ..Status::default()
        };
        for (program, title, label) in
            [("vim", "notes.md", "a · my-mac"), ("ssh", "claude · other", "claude · other"), ("ssh", "", "a · my-mac")]
        {
            tab.view_mut().note(status(program, title));
            assert_eq!(tab.label("my-mac"), label);
        }
    }

    #[test]
    fn a_title_is_one_line_of_what_can_be_read() {
        assert_eq!(one_line("vim · notes · my-mac"), "vim · notes · my-mac");
        assert_eq!(one_line(" two\r\nlines\tand \u{2028} more "), "two lines and more");
        assert_eq!(one_line("a\u{1b}[31m\u{7}b\u{9b}c"), "a[31mbc", "no control codes");
        assert_eq!(one_line("exe\u{202e}txt.\u{2066}"), "exetxt.", "nothing turned around");
        assert_eq!(
            one_line("👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}"),
            "👨\u{200d}👩\u{200d}👧 ❤\u{fe0f}",
            "emoji stay whole"
        );
        assert_eq!(one_line("\n \u{0}"), "");
        assert_eq!(one_line(&"é".repeat(100_000)).chars().count(), LONGEST);
    }
}
