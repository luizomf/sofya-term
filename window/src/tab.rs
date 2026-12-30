//! A tab: a session, and the window of it that shows.

use std::{
    mem,
    sync::atomic::{AtomicU64, Ordering},
};

use sofya_cli::Hop;
use sofya_panes::{Pane, session};
use winit::window::WindowId;

use crate::{
    calls::Heard,
    door::{Ask, Caller},
    far::{self, Told, machine_of},
    keys::Shortcut,
    link::News,
    missing::Missing,
    notice::Room,
    panel::Found,
    quit::Fate,
    saved::{SavedTab, Spot},
    shells::Shells,
    still::{Call, Target},
    system::Piece,
    view::View,
    window::{Found as Fetched, Place, Use},
};

/// In characters: no screen shows more of a title.
const LONGEST: usize = 256;

/// An event for the app from outside its windows, sent through winit's event loop.
#[derive(Debug)]
pub enum AppEvent {
    /// By the server at the other end of this link.
    Link(u64, News),
    /// What comes of the program in this pane: see `calls.rs`. None when its server is gone.
    Agent(u32, Option<Heard>),
    /// Something changed in the list, or a server started or ended.
    Listed,
    /// The app was opened again, as by a click in the Dock.
    Opened,
    /// With no window to take the key.
    Pressed(Shortcut),
    /// Whether the app may quit, as its user answered.
    Leaves(bool),
    /// Somebody looked whether the screen is its user's alone.
    Looked(Room),
    /// The user clicked on what a program in this pane had to say.
    Called(String),
    /// By another `sofya`, which waits for the answer.
    Asked(Ask, Caller),
    /// Where sessions could begin, for the panel of this window.
    Folders(WindowId, Found),
    /// By another machine, or on the way to it.
    Far(Told),
    /// Somebody typed `sofya` in this pane, at the end of an ssh, and there's none there.
    Missing(u32, Missing),
    /// Whether its user wants it at the end of this way.
    Answered(Vec<Hop>, bool),
    /// The user dragged these into the window.
    Dropped(WindowId, Vec<Piece>),
    /// What another program copied or selected, for this place in the window, from one that took its time.
    Fetched(WindowId, Place, Use, Fetched),
    /// What was on its way to another machine with this number is there, at these paths, or why it isn't.
    Sent(u64, Result<Vec<String>, String>),
    /// A page of the machine of this pane didn't open, for this reason.
    Unopened(u32, String),
    /// Its user said yes to what ends a pane, whose server was this process then, or its shell on another machine, where the app doesn't stop for the answer.
    Sure { pane: u32, process: Option<u32>, fate: Fate },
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
    /// What it showed before this session.
    pub before: Option<Spot>,
    /// The last plain one that it showed, while it shows another: the terminal that its user was in before any
    /// session, and goes back to when they leave them all.
    pub shell: Option<u32>,
    /// The windows where an ssh went from one machine to the next, up to the one that it shows: its user goes back by
    /// them, and sees them nowhere else.
    pub through: Vec<u32>,
    /// Those that it goes through no more, which end.
    pub over: Vec<u32>,
}

impl Tab {
    /// None if there's no such session.
    pub fn new(
        SavedTab { session: name, pane, before, shell, through, .. }: &SavedTab,
        panes: &[Pane],
    ) -> Option<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let views: Vec<_> = session(panes, name).cloned().map(View::new).collect();
        let front = views.iter().position(|view| view.pane.number == *pane).unwrap_or(0);
        let (session, before) = (name.clone(), before.clone());
        (!views.is_empty()).then(|| Self {
            id,
            session,
            views,
            front,
            before,
            shell: *shell,
            through: through.clone(),
            over: vec![],
        })
    }

    /// Shows the session of another in its place of the row, and remembers its own, unless that ended.
    pub fn turn_to(&mut self, other: Self) {
        let own = self.views.get(self.front).map(|view| Spot {
            session: self.session.clone(),
            pane: view.pane.number,
            plain: self.is_plain(),
            left: false,
        });
        let shell = own.as_ref().filter(|own| own.plain).map(|own| own.pane).or(self.shell);
        let (through, over) = (mem::take(&mut self.through), mem::take(&mut self.over));
        let shell = shell.filter(|_| !other.is_plain());
        *self = Self { id: self.id, before: own, shell, through, over, ..other };
        self.shorten();
    }

    /// Says that it came to this machine by the ssh in this window.
    pub fn come_through(&mut self, way: u32) {
        self.through.push(way);
        self.shorten();
    }

    /// Back in a window, or in a machine, that it went through, the rest of the way was a turn around: there's never a
    /// loop.
    fn shorten(&mut self) {
        let Some(shown) = self.views.get(self.front).map(|view| view.pane.number) else { return };
        let same = self.through.iter().position(|way| *way == shown);
        let near = || self.through.iter().position(|way| machine_of(*way) == machine_of(shown)).map(|at| at + 1);
        if let Some(length) = same.or_else(near) {
            let over: Vec<_> = self.through.drain(length..).filter(|way| *way != shown).collect();
            self.before = self.before.take().filter(|spot| !over.contains(&spot.pane));
            self.shell = self.shell.filter(|shell| !over.contains(shell));
            self.over.extend(over);
        }
    }

    /// The windows that it can go back to.
    pub fn behind(&self) -> impl Iterator<Item = u32> {
        self.before.iter().map(|spot| spot.pane).chain(self.shell).chain(self.through.iter().copied())
    }

    pub fn view(&self) -> &View {
        &self.views[self.front]
    }

    pub fn view_mut(&mut self) -> &mut View {
        &mut self.views[self.front]
    }

    pub fn saved(&self) -> SavedTab {
        let view = self.view();
        let folder = || view.folder().and_then(|folder| Some(folder.to_str()?.to_owned()));
        let folder = self.is_plain().then(|| folder().unwrap_or_default());
        let (before, through) = (self.before.clone(), self.through.clone());
        SavedTab { before, shell: self.shell, through, folder, ..(&view.pane).into() }
    }

    /// The same for one that is closed, with the folder where its shell is at this moment.
    pub fn closed(&self, list: &Shells) -> SavedTab {
        let saved = self.saved();
        let now =
            saved.folder.as_ref().and_then(|_| list.folder_of(&self.view().pane)?.to_str().map(ToOwned::to_owned));
        SavedTab { folder: now.or(saved.folder), ..saved }
    }

    /// Follows the list. `is_there` tells of a pane that isn't in `panes`, since only one that's known to be gone is a
    /// reason to close it. False if another window shows now, because the one that did ended.
    pub fn follow(&mut self, panes: &[Pane], is_there: impl Fn(u32) -> bool) -> bool {
        let front = self.views.get(self.front).map(|view| view.pane.number);
        // The session may have another name by now, which its windows know.
        let known = |view: &View| panes.iter().find(|pane| pane.number == view.pane.number);
        let named = self.views.get(self.front).and_then(known).or_else(|| self.views.iter().find_map(known));
        if let Some(pane) = named {
            self.session.clone_from(&pane.session);
        }
        let mut before = mem::take(&mut self.views);
        for pane in session(panes, &self.session) {
            let view = before.iter().position(|view| view.pane.number == pane.number).map(|at| before.remove(at));
            let mut view = view.unwrap_or_else(|| View::new(pane.clone()));
            view.pane = pane.clone();
            self.views.push(view);
        }
        self.views.extend(before.into_iter().filter(|view| is_there(view.pane.number)));
        self.views.sort_by_key(|view| (view.pane.order, view.pane.number));
        let place = self.views.iter().position(|view| Some(view.pane.number) == front);
        self.front = place.unwrap_or_else(|| self.next());
        place.is_some()
    }

    /// Which one to go to when the one in front ended: the last that somebody was in, awake ones first.
    fn next(&self) -> usize {
        let views = self.views.iter().enumerate();
        views.max_by_key(|(_, view)| (view.is_awake(), view.pane.visited)).map_or(0, |(index, _)| index)
    }

    /// The one that somebody was in before the one in front, of those that are awake.
    pub fn last(&self) -> Option<usize> {
        let others = self.views.iter().enumerate().filter(|(index, view)| *index != self.front && view.is_awake());
        others.max_by_key(|(_, view)| view.pane.visited).map(|(index, _)| index)
    }

    /// Takes up links to the windows that are awake, to hear how they are.
    pub fn listen(&mut self, list: &Shells, tell: impl Fn(AppEvent) + Clone + Send + 'static) {
        for view in &mut self.views {
            let tell = tell.clone();
            let found = view.find(list, move |id, news| tell(AppEvent::Link(id, news)));
            if let Err(error) = found.or_else(|error| if view.is_late() { Ok(()) } else { Err(error) }) {
                eprintln!("%{} can't be heard: {error}", view.pane.number);
            }
        }
    }

    pub fn has(&self, pane: u32) -> bool {
        self.views.iter().any(|view| view.pane.number == pane)
    }

    /// Whether whoever types there does it here.
    pub fn is_here(&self, pane: u32) -> bool {
        self.views.iter().any(|view| view.pane.number == pane && !view.is_elsewhere())
    }

    pub fn rang(&self) -> bool {
        self.views.iter().any(|view| view.rang)
    }

    /// Whether it's only a terminal, as far as its user knows: see `sofya_panes::is_plain`.
    pub fn is_plain(&self) -> bool {
        matches!(&self.views[..], [view] if view.pane.is_unnamed())
    }

    /// The session and its machine, or what a program that may have windows of its own calls itself: it knows better
    /// where its user is. The title of an ssh does if it has the host where that goes, since many shells only say a folder.
    /// One that is plain says what runs in it, and where. It has its machine too if others in the row do: `is_told`.
    pub fn label(&self, host: &str, is_told: bool) -> String {
        let view = self.view();
        let is_better = |title: &&str| view.goes_to().is_none_or(|there| has_name(title, there));
        let title = view.own_title().filter(|_| view.may_have_its_own_windows()).filter(is_better);
        let is_far = view.host().is_some();
        let host = view.host().unwrap_or(host);
        match title {
            // As Sofya calls its own, `session · machine`.
            Some(title) if !is_told || view.goes_to().is_some() || title.contains(" · ") => title.into(),
            Some(title) => format!("{title} · {host}"),
            None if !self.is_plain() => format!("{} · {host}", far::name(&self.session)),
            None if is_told && !is_far => format!("{} · {host}", view.place()),
            None => view.place(),
        }
    }

    /// Whether what it's called has its machine, whatever the others say.
    pub fn tells_machine(&self) -> bool {
        !self.is_plain() || self.view().host().is_some()
    }

    /// What it is in the row of tabs.
    pub fn target(&self, host: &str, is_told: bool) -> Target {
        Target {
            id: self.id,
            text: self.label(host, is_told),
            call: self.rang().then_some(Call::Rang),
            ..Target::default()
        }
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

/// Whether a title names this host. The name of a short one is a part of many words.
fn has_name(title: &str, host: &str) -> bool {
    let is_apart = |rest: Option<char>| !rest.is_some_and(|next| next.is_alphanumeric() || "-_".contains(next));
    title
        .match_indices(host)
        .any(|(at, _)| is_apart(title[..at].chars().next_back()) && is_apart(title[at + host.len()..].chars().next()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use sofya_panes::List;
    use sofya_wire::Status;

    use super::*;

    fn pane(number: u32, session: &str, visited: u64) -> Pane {
        Pane { number, session: session.into(), order: number, visited, ..Pane::default() }
    }

    fn tab(panes: &[Pane], front: u32) -> Tab {
        Tab::new(&SavedTab { session: "a".into(), pane: front, ..SavedTab::default() }, panes).unwrap()
    }

    fn numbers(tab: &Tab) -> Vec<u32> {
        tab.views.iter().map(|view| view.pane.number).collect()
    }

    /// Without a server, as far as the tab can tell.
    fn wake(view: &mut View) -> UnixStream {
        let (stream, server) = sofya_kernel::pair().unwrap();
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
            let mut tab = Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &panes).unwrap();
            tab.listen(&list.clone().into(), |_| ());
            assert!(tab.follow(&panes, |_| false) && !tab.views.iter().any(View::is_awake));
        }
        assert_eq!(std::fs::read_dir(list.folder()).unwrap().count(), 77, "no server left a lock");
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn after_one_that_ends_comes_one_that_is_awake() {
        let panes = [pane(1, "a", 9), pane(2, "a", 1), pane(3, "a", 2), pane(4, "a", 10)];
        let mut asleep = tab(&panes, 4);
        assert_eq!(asleep.last(), None, "it would wake one");
        assert!(!asleep.follow(&panes[..3], |_| false));
        assert_eq!(asleep.front, 0, "they all sleep");
        let mut tab = tab(&panes, 4);
        let _servers = [1, 2].map(|index| wake(&mut tab.views[index]));
        assert_eq!(tab.last(), Some(2), "its user was in the first one after that, and it sleeps");
        assert!(!tab.follow(&panes[..3], |_| false));
        assert_eq!(tab.front, 2);
    }

    #[test]
    fn a_tab_that_shows_another_session_is_the_same_tab_and_knows_where_it_was() {
        let mut panes = [pane(1, "a", 3), pane(2, "a", 9), pane(3, "b", 1)];
        let mut tab = tab(&panes, 2);
        let id = tab.id;
        let other = |session: &str| Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &panes);
        tab.turn_to(other("b").unwrap());
        assert_eq!((tab.id, tab.session.as_str(), numbers(&tab)), (id, "b", vec![3]));
        assert_eq!(tab.before, Some(Spot { session: "a".into(), pane: 2, plain: false, left: false }));
        assert_eq!(Tab::new(&tab.saved(), &panes).unwrap().before, tab.before, "the next time too");
        assert!(!tab.follow(&panes[..2], |_| false));
        tab.turn_to(other("a").unwrap());
        assert_eq!((tab.id, tab.session.as_str(), tab.before.is_none()), (id, "a", true), "b is gone");
        panes.swap(0, 1);
        (panes[0].order, panes[1].order) = (1, 2);
        assert!(tab.follow(&panes[..2], |_| false));
        assert_eq!((numbers(&tab), tab.view().pane.number), (vec![2, 1], 1), "in another order, the same one in front");
    }

    #[test]
    fn a_tab_knows_the_terminal_that_it_was_whatever_it_shows_after_that() {
        let plain = |number, name: &str| Pane { automatic: Some(name.into()), ..pane(number, name, 0) };
        let panes = [plain(1, "a"), pane(2, "b", 0), pane(3, "c", 0), plain(4, "d")];
        let other = |name: &str| Tab::new(&SavedTab { session: name.into(), ..SavedTab::default() }, &panes).unwrap();
        let mut tab = other("a");
        assert_eq!(tab.shell, None);
        for (name, shell) in [("b", Some(1)), ("c", Some(1)), ("a", None), ("b", Some(1)), ("d", None), ("c", Some(4))]
        {
            tab.turn_to(other(name));
            assert_eq!(tab.shell, shell, "{name}");
        }
        assert_eq!(Tab::new(&tab.saved(), &panes).unwrap().shell, Some(4), "the next time too");
    }

    #[test]
    fn a_tab_has_the_name_of_its_session_unless_a_tmux_or_an_ssh_knows_better() {
        let mut tab = tab(&[pane(1, "a", 0)], 1);
        let _server = wake(tab.view_mut());
        tab.view_mut().alternate = Some(false); // a prompt at the other side has a title too
        let status = |program: &str, title: &str| Status {
            programs: vec![program.into()],
            title: title.into(),
            ..Status::default()
        };
        for (program, title, label) in
            [("vim", "notes.md", "a · my-mac"), ("ssh", "claude · other", "claude · other"), ("ssh", "", "a · my-mac")]
        {
            tab.view_mut().note(status(program, title));
            assert_eq!(tab.label("my-mac", false), label);
        }
    }

    #[test]
    fn a_tab_in_an_ssh_says_where_that_goes_and_names_a_machine_as_the_others_do() {
        let begun = |command: &[&str]| Pane {
            automatic: Some("a".into()),
            folder: Some("/me/docs".into()),
            command: command.iter().map(Into::into).collect(),
            rerun: true,
            ..pane(1, "a", 0)
        };
        let ssh = tab(&[begun(&["/usr/bin/ssh", "me@anvil"])], 1);
        assert_eq!([false, true].map(|is_told| ssh.label("my-mac", is_told)), ["ssh anvil", "ssh anvil · my-mac"]);
        let mut plain = tab(&[begun(&[])], 1);
        let _server = wake(plain.view_mut());
        let status = |program: &str, title: &str| Status {
            programs: vec![program.into()],
            title: title.into(),
            ..Status::default()
        };
        plain.view_mut().note(status("zsh", ""));
        assert_eq!([false, true].map(|is_told| plain.label("my-mac", is_told)), ["zsh · docs", "zsh · docs · my-mac"]);
        // Nobody could tell where it goes.
        for (title, told) in [("me", "me · my-mac"), ("garden · anvil", "garden · anvil")] {
            plain.view_mut().note(status("ssh", title));
            assert_eq!((plain.label("my-mac", false).as_str(), plain.label("my-mac", true).as_str()), (title, told));
        }
        plain.view_mut().go_to("anvil");
        for (title, told) in [
            ("me", "ssh anvil · my-mac"),
            ("~/anvils", "ssh anvil · my-mac"),
            ("me@anvil: ~", "me@anvil: ~"),
            ("~/anvils · anvil", "~/anvils · anvil"),
            ("me@anvil.home:~", "me@anvil.home:~"),
        ] {
            plain.view_mut().note(status("ssh", title));
            assert_eq!(plain.label("my-mac", true), told);
        }
        plain.view_mut().note(status("zsh", ""));
        assert_eq!(plain.label("my-mac", true), "zsh · docs · my-mac", "it's back");
    }

    #[test]
    fn a_tab_that_nobody_named_says_what_runs_in_it_and_where() {
        let begun = Pane { automatic: Some("a".into()), folder: Some("/me/docs".into()), ..pane(1, "a", 0) };
        let mut tab = tab(std::slice::from_ref(&begun), 1);
        let _server = wake(tab.view_mut());
        let status = |program: &str| Status { programs: vec![program.into()], ..Status::default() };
        tab.view_mut().note(status("zsh"));
        assert_eq!((tab.is_plain(), tab.label("my-mac", false)), (true, "zsh · docs".into()));
        tab.view_mut().note(Status { title: "claude · other".into(), ..status("ssh") });
        assert_eq!(tab.label("my-mac", false), "claude · other");
        tab.view_mut().note(status("zsh"));
        for panes in [
            vec![begun.clone(), pane(2, "a", 0)],
            vec![Pane { name: "logs".into(), ..begun.clone() }],
            vec![Pane { session: "work".into(), ..begun.clone() }],
            vec![Pane { automatic: None, ..begun.clone() }],
        ] {
            tab.follow(&panes, |_| false);
            assert!(!tab.is_plain() && tab.label("my-mac", false).ends_with(" · my-mac"), "{panes:?}");
        }
        let back = Pane { automatic: Some("work".into()), session: "work".into(), ..begun };
        tab.follow(&[back], |_| false);
        assert!(tab.is_plain());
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
