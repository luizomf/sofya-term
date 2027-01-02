//! What the app keeps for the next start: its windows, their tabs, and the ones that were closed. This is only the
//! layout. The list has the shells, and nothing here removes one.

use std::{
    collections::HashSet,
    fs::{self, File, TryLockError},
    io, iter,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sofya_panes::{Former, List, Pane, Spot as Place, Window, Windows, replace};
use winit::dpi::{PhysicalPosition, PhysicalSize};

use crate::{Outcome, system};

/// How long an app that quits may take to release the file.
const PATIENCE: Duration = Duration::from_millis(500);

/// The place of a window in physical pixels, including its title bar if it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub const fn new(position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Self {
        Self { x: position.x, y: position.y, width: size.width, height: size.height }
    }

    pub const fn position(&self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(self.x, self.y)
    }

    pub const fn size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.width, self.height)
    }

    pub fn has_middle_in(&self, corner: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
        let inside = |at: i32, length: u32, from: i32, room: u32| {
            (from..from.saturating_add_unsigned(room)).contains(&at.saturating_add_unsigned(length / 2))
        };
        inside(self.x, self.width, corner.x, size.width) && inside(self.y, self.height, corner.y, size.height)
    }

    const fn sides(&self) -> [i32; 4] {
        let [right, bottom] = [self.x.saturating_add_unsigned(self.width), self.y.saturating_add_unsigned(self.height)];
        [self.x, self.y, right, bottom]
    }

    /// The place for a new window near this one, inside of `room`, the free part of the screen: a `step` to the right
    /// and down, starting again at the edge of the room when there's no more space. If it would hide this window, or be
    /// right where one of the `others` is, it's a step smaller. `others` includes this one.
    pub fn beside(self, others: &[Self], step: u32, room: Self) -> Self {
        let next = |at: i32, length: u32, from: i32, all: u32| {
            let at = at.saturating_add_unsigned(step);
            if (from..=from.saturating_add_unsigned(all - length)).contains(&at) { at } else { from }
        };
        let [left, top, right, bottom] = room.sides();
        let least = (step / 2).cast_signed();
        let is_free = |new: &Self| {
            let new = new.sides();
            // How far the visible part of another window comes out from under this one, on each side.
            let out = |other: &Self| {
                let other = other.sides();
                let [before, above] = [new[0] - other[0].max(left), new[1] - other[1].max(top)];
                [before, above, other[2].min(right) - new[2], other[3].min(bottom) - new[3]]
            };
            let is_same = |other: &Self| out(other).iter().all(|by| by.abs() < least);
            out(&self).iter().any(|by| *by >= least) && !others.iter().any(is_same)
        };
        let mut new = Self { width: self.width.min(room.width), height: self.height.min(room.height), ..self };
        for _ in 0..=others.len() {
            (new.x, new.y) = (self.x, self.y);
            for _ in 0..=others.len() {
                new.x = next(new.x, new.width, room.x, room.width);
                new.y = next(new.y, new.height, room.y, room.height);
                if is_free(&new) {
                    return new;
                }
            }
            (new.width, new.height) = (new.width.saturating_sub(step), new.height.saturating_sub(step));
        }
        new
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    pub session: String,
    pub pane: u32,
    /// It had no name, so another session that has it now isn't the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
    /// Its user left it for a prompt, so it doesn't come back when the shell there ends.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
}

impl Spot {
    /// Its pane, even if the session was renamed. Another pane of the session, if that one is gone.
    pub fn find<'a>(&self, windows: &Windows<'a>) -> Option<&'a Pane> {
        let named = || windows.current(&self.session).map(Window::current).filter(|_| !self.plain);
        windows.pane(self.pane).or_else(named)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub session: String,
    pub pane: u32,
    /// What it showed before this session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Spot>,
    /// The plain terminal that it was before any session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<u32>,
    /// The shells that showed together with that one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub behind: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub through: Vec<u32>,
    /// The folder of its shell, for a tab with no name. Its shell ends when the tab is closed, and reopening the tab
    /// begins another one there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The other shells of a tab with no name. Any of them is this tab, since the one in front may have ended.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<u32>,
    /// How a tab with no name and several shells was, for when it's closed: they may all end with it.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "if_known")]
    pub former: Option<Former>,
    /// The panes that have all the room of their windows, while the ones beside them don't show.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zoomed: Vec<u32>,
}

impl SavedTab {
    /// The pane that it had in front, or else another that it had, or of that session.
    pub fn find<'a>(&self, windows: &Windows<'a>) -> Option<&'a Pane> {
        let spot = Spot { session: self.session.clone(), pane: self.pane, plain: self.folder.is_some(), left: false };
        spot.find(windows).or_else(|| {
            let others = self.others.iter().filter_map(|other| windows.pane(*other));
            others.max_by_key(|pane| pane.visited)
        })
    }

    /// Whether its user can go back from it to this pane of a plain terminal.
    pub fn has_behind(&self, pane: &Pane) -> bool {
        self.shell == Some(pane.number)
            || self.behind.contains(&pane.number)
            || self.through.contains(&pane.number)
            || self.before.as_ref().is_some_and(|spot| spot.plain && spot.pane == pane.number)
    }

    pub fn panes(&self) -> impl Iterator<Item = u32> {
        let before = self.before.iter().map(|spot| spot.pane);
        let behind = self.shell.into_iter().chain(self.behind.iter().copied());
        before.chain(behind).chain(self.through.iter().copied()).chain(self.own())
    }

    /// The pane that it had in front, and the others that are known.
    fn own(&self) -> impl Iterator<Item = u32> {
        iter::once(self.pane).chain(self.others.iter().copied())
    }

    pub fn is_of(&self, pane: &Pane) -> bool {
        if self.folder.is_some() { self.own().any(|own| own == pane.number) } else { self.session == pane.session }
    }
}

impl From<&Pane> for SavedTab {
    fn from(pane: &Pane) -> Self {
        Self { session: pane.session.clone(), pane: pane.number, ..Self::default() }
    }
}

#[expect(clippy::struct_excessive_bools, reason = "each is written down by its name")]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindow {
    /// When it was made, in nanoseconds since 1970, which makes it unique. The window that opens with its tabs later
    /// has the same. 0 before it's made.
    pub born: u64,
    /// Where it is, or where it goes back to from full screen. None to let the system choose.
    pub area: Option<Area>,
    pub full_screen: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The panel lists the panes that sleep, and not only their number.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unfolded: bool,
    /// Whether it has a title bar is the opposite of the setting.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other_bar: bool,
    /// Its user doesn't want the status line.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_status: bool,
    /// The index of the tab in front.
    pub front: usize,
    pub tabs: Vec<SavedTab>,
}

impl SavedWindow {
    /// How a window is that has no other to be like: the first one of somebody who never had any.
    pub fn first() -> Self {
        Self { other_bar: system::FIRST_BAR != system::BAR, ..Self::default() }
    }
}

/// Tabs that were closed together: one of a window, or all of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Closed {
    /// The window, with only those tabs.
    pub window: SavedWindow,
    /// The panes of the tabs to their left, which stayed.
    pub left: Vec<u32>,
    /// It was no tab, but the shell of this one alone, and this is its place in the window that it was closed out of.
    /// An older app knows nothing of it, and passes over such a tab, since its session is in another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split: Option<ClosedSplit>,
}

/// Where a shell was that its user closed out of a split window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClosedSplit {
    pub spot: Place,
    /// Its folder, if that's known. It may end when it's closed, and then another begins there.
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub windows: Vec<SavedWindow>,
    /// The last one closed is at the end.
    #[serde(deserialize_with = "those_known")]
    pub closed: Vec<Closed>,
    /// The panes that their user marked as not seen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<u32>,
    /// Those with an answer that nobody has seen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<u32>,
    /// Those whose agent ended its turn with something of it still running, which nothing tells an app that starts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<u32>,
    /// Those whose agent says what it answered, which is only learned as it does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speaking: Vec<u32>,
    /// How the last window was, while there's none: the next one is as that, also in the next app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<SavedWindow>,
}

/// What a later version wrote in another way is None, and the tab that it's about stays.
fn if_known<'from, D: Deserializer<'from>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Value::deserialize(from).map(|value| serde_json::from_value(value).ok())
}

/// Without those that a later version wrote in another way. Each goes as a whole: without its place, a shell that was
/// closed out of a window would be a tab.
fn those_known<'from, D: Deserializer<'from>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let all = Vec::<Value>::deserialize(from)?;
    Ok(all.into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect())
}

impl Saved {
    /// None if there's no such file, or it can't be understood.
    ///
    /// # Errors
    /// When it can't be read. It isn't taken for missing then, or it would be written over.
    pub fn read(list: &List) -> io::Result<Option<Self>> {
        match fs::read(path(list)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            read => Ok(serde_json::from_slice(&read?).ok()),
        }
    }

    /// Renames a file that can't be understood, for its user to look at. The next one takes its place even if the
    /// renaming fails, since a terminal that doesn't open is worse. False if there's no such file.
    pub fn set_aside(list: &List) -> bool {
        let (path, aside) = (path(list), path(list).with_extension("unread"));
        match fs::rename(&path, &aside) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            Err(error) => eprintln!("{} makes no sense, and can't be kept: {error}", path.display()),
            Ok(()) => eprintln!("{} makes no sense, and is {} now", path.display(), aside.display()),
        }
        true
    }

    /// What to open at the start. Each tab keeps a pane that still exists, and no pane is in two tabs. Closed tabs are
    /// back in place if something still runs in them. With nothing saved, there's a tab for each session that is
    /// `awake`. When every window lost its tabs, the next one is as the last of them was.
    pub fn begin(found: Option<Self>, windows: &Windows<'_>, awake: impl Fn(u32) -> bool) -> Self {
        let runs =
            |session: &str| windows.panes().any(|pane| pane.session == session && !pane.covered && awake(pane.number));
        let Some(found) = found else {
            let tabs = windows.sessions().into_iter().filter(|session| runs(session));
            let tabs =
                tabs.filter_map(|session| windows.current(session)).map(|window| SavedTab::from(window.current()));
            let windows = tabs.map(|tab| SavedWindow { tabs: vec![tab], ..SavedWindow::default() }).collect();
            return Self { windows, ..Self::default() };
        };
        let mut seen = HashSet::new();
        let (mut open, mut ended) = (vec![], None);
        for window in found.windows {
            let look = SavedWindow { tabs: vec![], front: 0, ..window };
            match still_there(window, windows, &mut seen, false) {
                Some(window) => open.push(window),
                None => ended = Some(look),
            }
        }
        let mut closed = vec![];
        for Closed { window, left, split } in found.closed.into_iter().rev() {
            // What showed beside it may have to come back first.
            if split.is_some() {
                closed.push(Closed { window, left, split });
                continue;
            }
            let Some(window) = still_there(window, windows, &mut seen, true) else { continue };
            if !window.tabs.iter().any(|tab| tab.find(windows).is_some() && runs(&tab.session)) {
                closed.push(Closed { window, left, split });
            } else if let Some(open) = open.iter_mut().find(|open| open.born == window.born && open.born != 0) {
                let row: Vec<_> = open.tabs.iter().map(|tab| tab.session.as_str()).collect();
                let place = place_after(&left, &row, windows);
                open.front += if open.front >= place { window.tabs.len() } else { 0 };
                open.tabs.splice(place..place, window.tabs);
            } else {
                open.push(window);
            }
        }
        closed.reverse();
        let Self { marked, answers, waiting, speaking, last, .. } = found;
        // Somebody chose how that window was, and a first window is only for who never had one.
        let last = last.or_else(|| ended.filter(|_| open.is_empty()));
        Self { windows: open, closed, marked, answers, waiting, speaking, last }
    }
}

/// Drops tabs whose session is gone, or is in another tab already. A tab that was `closed` may have ended with its
/// session, and can begin again.
fn still_there(
    mut window: SavedWindow,
    windows: &Windows<'_>,
    seen: &mut HashSet<String>,
    closed: bool,
) -> Option<SavedWindow> {
    let mut tabs = vec![];
    let mut front = 0;
    for (index, tab) in window.tabs.iter().enumerate() {
        let found = match tab.find(windows) {
            None if closed && tab.folder.is_some() => tab.clone(),
            Some(pane) if seen.insert(pane.session.clone()) => {
                let folder = tab.folder.clone().filter(|_| pane.is_unnamed());
                SavedTab { session: pane.session.clone(), pane: pane.number, folder, ..tab.clone() }
            }
            _ => continue,
        };
        if index <= window.front {
            front = tabs.len();
        }
        tabs.push(found);
    }
    (window.tabs, window.front) = (tabs, front);
    (!window.tabs.is_empty()).then_some(window)
}

/// Where to put something back in a row of these sessions, if the tabs to its left had these panes: after the last of
/// them that is still there.
pub fn place_after(left: &[u32], row: &[&str], windows: &Windows<'_>) -> usize {
    let beside: HashSet<_> =
        windows.panes().filter(|pane| left.contains(&pane.number)).map(|pane| pane.session.as_str()).collect();
    row.iter().rposition(|session| beside.contains(session)).map_or(0, |index| index + 1)
}

/// The file, which only one app may write at a time.
pub struct Keeper {
    path: PathBuf,
    written: Vec<u8>,
    _lock: File,
}

impl Keeper {
    /// None when another app has it.
    pub fn take(list: &List) -> Outcome<Option<Self>> {
        let path = path(list);
        let lock = File::options().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
        let end = Instant::now() + PATIENCE;
        while let Err(error) = lock.try_lock() {
            if let TryLockError::Error(error) = error {
                return Err(error.into());
            }
            if Instant::now() > end {
                return Ok(None);
            }
            thread::sleep(PATIENCE / 50);
        }
        Ok(Some(Self { path, written: vec![], _lock: lock }))
    }

    pub fn save(&mut self, saved: &Saved) -> Outcome<()> {
        let bytes = serde_json::to_vec_pretty(saved)?;
        if bytes != self.written {
            replace(&self.path, &bytes)?;
            self.written = bytes;
        }
        Ok(())
    }
}

fn path(list: &List) -> PathBuf {
    list.state().join("windows.json")
}

#[cfg(test)]
mod tests {
    use sofya_panes::Splits;

    use super::*;
    use crate::folder::Folder;

    fn panes() -> Vec<Pane> {
        let pane = |(number, session): (u32, &str)| Pane { number, session: session.into(), ..Pane::default() };
        [(1, "a"), (2, "a"), (3, "b"), (4, "c"), (5, "d")].map(pane).into()
    }

    fn begin(found: Option<Saved>, awake: impl Fn(u32) -> bool) -> Saved {
        Saved::begin(found, &Windows::of(&panes(), &Splits::default()), awake)
    }

    fn window(born: u64, front: usize, tabs: &[(&str, u32)]) -> SavedWindow {
        let tab =
            |(session, pane): &(&str, u32)| SavedTab { session: (*session).into(), pane: *pane, ..SavedTab::default() };
        SavedWindow { born, front, tabs: tabs.iter().map(tab).collect(), ..SavedWindow::default() }
    }

    fn shown(windows: &[SavedWindow]) -> Vec<String> {
        let names = |window: &SavedWindow| {
            let tabs: Vec<_> = window.tabs.iter().map(|tab| format!("{}%{}", tab.session, tab.pane)).collect();
            format!("{} {}", tabs.join(" "), window.front)
        };
        windows.iter().map(names).collect()
    }

    /// Its user goes back to this version for a while, and finds their tabs.
    #[test]
    fn what_a_later_version_wrote_in_another_way_takes_no_tab_along() {
        let known = r#"{"windows":[{"born":1,"front":0,"tabs":[{"session":"a","pane":1},{"session":"b","pane":3,
            "former":{"shape":{"across":0.5,"first":3,"second":4},"folders":{}}}]}],
            "closed":[{"window":{"born":1,"tabs":[{"session":"c","pane":4}]},"left":[]},
            {"window":{"born":1,"tabs":[{"session":"a","pane":2}]},"left":[],
            "split":{"spot":{"of":1,"whole":false,"side":"Right","share":0.5},"folder":null}}]}"#;
        let read = |from: &str, to: &str| {
            assert!(known.contains(from));
            let saved: Saved = serde_json::from_str(&known.replace(from, to)).unwrap();
            let has_former = saved.windows[0].tabs[1].former.is_some();
            let closed: Vec<_> = saved.closed.iter().map(|closed| closed.split.is_some()).collect();
            assert_eq!(shown(&saved.windows), ["a%1 b%3 0"]);
            (has_former, closed)
        };
        assert_eq!(read("", ""), (true, vec![false, true]));
        assert_eq!(read("across", "tabs"), (false, vec![false, true]));
        assert_eq!(read("Right", "Middle"), (true, vec![false]), "and the one that it's about isn't taken for a tab");
    }

    #[test]
    fn tabs_come_back_as_they_were_but_for_those_that_ended() {
        let windows = vec![
            window(1, 2, &[("a", 2), ("gone", 9), ("b", 3)]),
            window(2, 0, &[("gone", 8)]),
            window(3, 0, &[("old name", 4), ("a", 1)]),
        ];
        let begun = begin(Some(Saved { windows, ..Saved::default() }), |_| false);
        assert_eq!(shown(&begun.windows), ["a%2 b%3 1", "c%4 0"], "a session has one tab, and keeps it when renamed");
        let ended = vec![window(1, 0, &[("a", 9)])];
        let begun = begin(Some(Saved { windows: ended, ..Saved::default() }), |_| false);
        assert_eq!(shown(&begun.windows), ["a%1 0"], "another window of the same session is still there");
    }

    #[test]
    fn a_closed_tab_comes_back_to_its_place_if_something_runs_in_it() {
        let closed =
            |born, tabs: &[_], left: &[u32]| Closed { window: window(born, 0, tabs), left: left.into(), split: None };
        let saved = Saved {
            windows: vec![window(1, 1, &[("a", 1), ("d", 5)])],
            // From a row of a, b, c and d: first b was closed, and then c.
            closed: vec![closed(1, &[("b", 3)], &[1, 2]), closed(1, &[("c", 4)], &[1, 2])],
            marked: vec![3],
            answers: vec![4],
            waiting: vec![5],
            speaking: vec![5, 6],
            last: None,
        };
        let begun = begin(Some(saved.clone()), |_| true);
        assert_eq!((shown(&begun.windows), begun.closed), (vec!["a%1 b%3 c%4 d%5 3".into()], vec![]));
        assert_eq!((begun.marked, begun.answers), (vec![3], vec![4]));
        assert_eq!((begun.waiting, begun.speaking), (vec![5], vec![5, 6]));
        let begun = begin(Some(saved.clone()), |pane| pane == 3);
        assert_eq!(shown(&begun.windows), ["a%1 b%3 d%5 2"]);
        assert_eq!(begun.closed, saved.closed[1..], "it sleeps, and waits to be asked for");
        let alone = Saved { windows: vec![], ..saved };
        assert_eq!(shown(&begin(Some(alone), |_| true).windows), ["b%3 c%4 1"]);
    }

    /// Its shell may run on as a window of the same session, which is no reason to open a tab for it.
    #[test]
    fn a_shell_closed_out_of_a_split_window_waits_to_be_asked_for_and_says_where_it_was() {
        let spot = Place { of: 1, whole: false, with: None, side: sofya_panes::Side::Right, share: 0.25 };
        let split = Some(ClosedSplit { spot, folder: Some("/a".into()) });
        let closed = vec![Closed { window: window(1, 0, &[("b", 3)]), left: vec![], split }];
        let saved = Saved { windows: vec![window(1, 0, &[("a", 1)])], closed, ..Saved::default() };
        let text = serde_json::to_string(&saved).unwrap();
        let read: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(read, saved);
        let begun = begin(Some(read), |_| true);
        assert_eq!((shown(&begun.windows), begun.closed), (vec!["a%1 0".into()], saved.closed));
        assert!(!serde_json::to_string(&begun.windows).unwrap().contains("former"), "nor is it in any other tab");
    }

    /// As when somebody opens each window from the last one, over and over.
    #[test]
    fn a_new_window_is_all_on_the_screen_and_hides_no_other() {
        let area = |x, y, width, height| Area { x, y, width, height };
        // Below a menu bar and beside a Dock, on a screen to the left of the main one.
        let room = area(-1800, 40, 1700, 1000);
        let is_in = |new: &Area| {
            let ([left, top, right, bottom], room) = (new.sides(), room.sides());
            left >= room[0] && top >= room[1] && right <= room[2] && bottom <= room[3]
        };
        for (first, second) in [
            (area(-1700, 100, 800, 600), area(-1670, 130, 800, 600)),
            (area(-900, 440, 800, 600), area(-1800, 40, 800, 600)), // in the last corner
            (area(-1500, 40, 800, 1000), area(-1470, 40, 800, 1000)), // as high as the room
            (room, area(-1770, 70, 1670, 970)),
            (area(-1810, 0, 1800, 1100), area(-1780, 40, 1670, 970)), // under the edges
            (area(-1800, 200, 1700, 1000), area(-1770, 40, 1670, 970)), // lower than the screen, and it would be hidden
        ] {
            let mut all = vec![first];
            for _ in 0..12 {
                let new = all.last().unwrap().beside(&all, 30, room);
                assert!(is_in(&new), "{new:?} of {all:?}");
                // A part of some side of each other window shows.
                let differs = |other: &Area| {
                    let by = [new.x.abs_diff(other.x), new.y.abs_diff(other.y)];
                    by.iter().any(|by| *by >= 30) || other.width >= new.width + 30 || new.width >= other.width + 30
                };
                assert!(all.iter().all(differs), "{new:?} of {all:?}");
                all.push(new);
            }
            assert_eq!(all[1], second, "beside {first:?}");
            let narrowest = all.iter().map(|area| area.width).min().unwrap();
            assert!(narrowest + 4 * 30 >= first.width.min(room.width), "{narrowest} after twelve of {first:?}");
        }
        // Somebody went back to the first one, and opened another from there.
        let (first, second) = (area(-1700, 100, 800, 600), area(-1670, 130, 800, 600));
        assert_eq!(first.beside(&[first, second], 30, room), area(-1640, 160, 800, 600));
    }

    #[test]
    fn a_closed_tab_that_nobody_named_waits_for_its_user_though_it_ended_and_is_no_other() {
        let ended = |pane| {
            let mut window = window(1, 0, &[("a", pane)]);
            window.tabs[0].folder = Some("/me/a".into());
            window
        };
        let closed = Closed { window: ended(9), left: vec![5], split: None };
        let saved = Saved {
            windows: vec![ended(8), window(1, 0, &[("a", 1)])],
            closed: vec![closed.clone()],
            ..Saved::default()
        };
        let begun = begin(Some(saved), |_| true);
        assert_eq!((shown(&begun.windows), begun.closed), (vec!["a%1 0".into()], vec![closed]));
        let tab = &ended(1).tabs[0];
        assert!(
            tab.is_of(&panes()[0])
                && !tab.is_of(&panes()[1])
                && tab.find(&Windows::of(&panes()[1..], &Splits::default())).is_none()
        );
        let named = begin(Some(Saved { windows: vec![ended(1)], ..Saved::default() }), |_| true);
        assert_eq!(named.windows[0].tabs[0].folder, None, "somebody gave it a name meanwhile");
    }

    /// A first window is for who never had one. Somebody whose windows all ended with their sessions had one, and chose
    /// how it was.
    #[test]
    fn the_look_of_a_window_whose_tabs_are_all_gone_is_kept_for_the_next_one() {
        let gone = SavedWindow { other_bar: true, no_status: true, ..window(7, 1, &[("x", 8), ("y", 9)]) };
        let look = SavedWindow { other_bar: true, no_status: true, born: 7, ..SavedWindow::default() };
        let found = Saved { windows: vec![window(6, 0, &[("z", 7)]), gone.clone()], ..Saved::default() };
        let saved = begin(Some(found), |_| true);
        assert_eq!((shown(&saved.windows), saved.last), (vec![], Some(look)));

        // What was written down as the last one comes first, and a window that is still there needs neither.
        let last = Some(SavedWindow { pinned: true, ..SavedWindow::default() });
        let saved =
            begin(Some(Saved { windows: vec![gone.clone()], last: last.clone(), ..Saved::default() }), |_| true);
        assert_eq!(saved.last, last);
        let saved = begin(Some(Saved { windows: vec![gone, window(8, 0, &[("a", 1)])], ..Saved::default() }), |_| true);
        assert_eq!((shown(&saved.windows), saved.last), (vec!["a%1 0".to_owned()], None));
        assert_eq!(begin(Some(Saved::default()), |_| true).last, None, "and a file with nothing says nothing");
    }

    #[test]
    fn a_panel_that_listed_what_sleeps_does_the_next_time() {
        let mut open = window(1, 0, &[("a", 1)]);
        assert!(!serde_json::to_string(&open).unwrap().contains("unfolded"), "an older Sofya wrote nothing of it");
        open.unfolded = true;
        let read: SavedWindow = serde_json::from_str(&serde_json::to_string(&open).unwrap()).unwrap();
        assert!(read.unfolded);
        let begun = begin(Some(Saved { windows: vec![read], ..Saved::default() }), |_| true);
        assert!(begun.windows[0].unfolded);
    }

    #[test]
    fn with_nothing_written_down_what_runs_has_a_tab_and_what_sleeps_does_not() {
        let begun = begin(None, |pane| pane == 2 || pane == 4);
        assert_eq!(shown(&begun.windows), ["a%1 0", "c%4 0"]);
        assert_eq!(begin(Some(Saved::default()), |_| true), Saved::default(), "nobody ever saw them");
    }

    #[test]
    fn a_tab_goes_back_beside_its_neighbour_wherever_that_is_now() {
        let place = |left: &[u32], row: &[&str]| place_after(left, row, &Windows::of(&panes(), &Splits::default()));
        assert_eq!(place(&[], &["a", "b"]), 0);
        assert_eq!(place(&[1], &["a", "b"]), 1);
        assert_eq!(place(&[1], &["new", "a", "b"]), 2, "another came before it");
        assert_eq!(place(&[1, 3], &["a", "c"]), 1, "one of the two was closed too");
        assert_eq!(place(&[9], &["a", "c"]), 0);
    }

    #[test]
    fn one_app_writes_at_a_time_and_what_is_written_reads_the_same() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        assert_eq!(Saved::read(&list).unwrap(), None);
        let mut keeper = Keeper::take(&list).unwrap().unwrap();
        assert!(Keeper::take(&list).unwrap().is_none());
        let area = Some(Area { x: -100, y: 40, width: 960, height: 640 });
        let mut window = SavedWindow { area, full_screen: true, ..window(u64::MAX, 1, &[("a", 1), ("b", 3)]) };
        window.tabs[1].before = Some(Spot { session: "c".into(), pane: 4, plain: true, left: false });
        let saved = Saved {
            windows: vec![window.clone()],
            last: Some(window.clone()),
            closed: vec![Closed { window, left: vec![1, 2], split: None }],
            marked: vec![1],
            answers: vec![],
            waiting: vec![2],
            speaking: vec![],
        };
        keeper.save(&saved).unwrap();
        assert_eq!(Saved::read(&list).unwrap(), Some(saved));
        drop(keeper);
        assert!(Keeper::take(&list).unwrap().is_some());
        let broken = "{\"windows\": [{}";
        fs::write(list.state().join("windows.json"), broken).unwrap();
        for _ in 0..2 {
            assert_eq!(Saved::read(&list).unwrap(), None);
            Saved::set_aside(&list); // there's nothing left to do the second time
            assert_eq!(fs::read_to_string(list.state().join("windows.unread")).unwrap(), broken);
        }
        fs::write(list.state().join("windows.json"), "{\"later\": 1, \"windows\": [{\"tabs\": []}]}").unwrap();
        assert_eq!(Saved::read(&list).unwrap().unwrap().windows.len(), 1, "from a build that keeps more");
    }

    #[test]
    fn a_tab_keeps_what_it_showed_before_and_one_from_an_older_build_had_nothing() {
        let old = r#"{"windows": [{"born": 1, "tabs": [{"session": "a", "pane": 2}]}], "closed": []}"#;
        let mut saved: Saved = serde_json::from_str(old).unwrap();
        assert_eq!(saved.windows, [window(1, 0, &[("a", 2)])]);
        let before = Some(Spot { session: "b".into(), pane: 3, plain: false, left: true });
        saved.windows[0].tabs[0].before.clone_from(&before);
        assert_eq!(begin(Some(saved), |_| false).windows[0].tabs[0].before, before);
    }

    #[test]
    fn a_window_comes_back_only_where_it_can_be_seen() {
        let area = Area { x: -100, y: 40, width: 960, height: 640 };
        let screen = PhysicalSize::new(1920, 1080);
        assert!(area.has_middle_in(PhysicalPosition::new(0, 0), screen));
        assert!(!area.has_middle_in(PhysicalPosition::new(1920, 0), screen), "that one is on the right");
    }
}
