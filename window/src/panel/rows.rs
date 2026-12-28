//! What the panel lists, and the window that the cursor is on. Nothing here draws, or knows of servers.
//!
//! The order is decided when the panel opens, and when the search takes the keyboard. Until then each session
//! stays where it is, whatever happens in it: nobody goes to a place that has just become another.

use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
};

use super::find::{Match, Order, Rank, find};

/// A window of a session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Entry {
    pub pane: u32,
    /// In its session, from 1. It's 0 for the only one of a session that nobody named, which has none to show.
    pub number: usize,
    pub name: String,
    /// Empty if it would say nothing new.
    pub title: String,
    pub awake: bool,
    pub rang: bool,
    pub printed: bool,
    /// The user is in it.
    pub here: bool,
    /// As in the list: when somebody last went to it.
    pub visited: u64,
}

impl Entry {
    /// The first is where the user is, then where they were before, as far back as anyone knows. One that was put
    /// to sleep comes after those that are awake: nobody goes back there by accident.
    const fn use_order(&self) -> (bool, bool, bool, Reverse<u64>) {
        (!self.here, self.visited == 0, !self.awake, Reverse(self.visited))
    }

    /// What it takes to go there: nothing much, nothing at all, or to wake it.
    const fn effort(&self) -> u8 {
        match (self.here, self.awake) {
            (false, true) => 0,
            (true, _) => 1,
            (false, false) => 2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The one that no other has.
    pub key: String,
    /// What it says here: the same, if somebody gave it.
    pub name: String,
    pub entries: Vec<Entry>,
}

impl Session {
    fn is_awake(&self) -> bool {
        self.entries.iter().any(|entry| entry.awake)
    }

    fn has(&self, pane: u32) -> bool {
        self.entries.iter().any(|entry| entry.pane == pane)
    }
}

/// What the cursor may be on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Window(u32),
    /// One with no session, to begin one there.
    Folder(PathBuf),
}

/// The letters that matched, in each part of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    pub number: Vec<usize>,
    pub name: Vec<usize>,
    pub title: Vec<usize>,
}

/// A window, or a folder, as it's shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub item: Item,
    /// Nothing but its name if it's a folder's.
    pub entry: Entry,
    pub lit: Lit,
}

/// A session, or a folder, with what is shown of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub lit: Vec<usize>,
    /// None of its windows is awake, shown here or not.
    pub asleep: bool,
    /// Its windows are side by side.
    pub is_line: bool,
    pub rows: Vec<Row>,
}

impl Entry {
    /// Its number, as far as it has one.
    pub fn digits(&self) -> String {
        if self.number == 0 { String::new() } else { self.number.to_string() }
    }
}

impl Group {
    pub fn has(&self, item: &Item) -> bool {
        self.rows.iter().any(|row| row.item == *item)
    }
}

/// Where a key takes the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// So many rows down, or up.
    Down(isize),
    /// So many windows to the right, or to the left, in a session that has them side by side.
    Right(isize),
    /// To the window that comes after this one as the list reads, or before it, going round.
    Next,
    Previous,
    First,
    Last,
}

/// What a folder says in the place of a window.
const NEW: &str = "new session";

#[derive(Debug, Default)]
pub struct Rows {
    /// As shown, and whether each one has its windows side by side.
    sessions: Vec<(Session, bool)>,
    folders: Vec<PathBuf>,
    query: String,
    groups: Vec<Group>,
    cursor: Option<Item>,
}

impl Rows {
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub const fn cursor(&self) -> Option<&Item> {
        self.cursor.as_ref()
    }

    /// The group and the row that the cursor is on.
    pub fn chosen(&self) -> Option<(&Group, &Row)> {
        let cursor = self.cursor.as_ref()?;
        self.groups.iter().find_map(|group| Some((group, group.rows.iter().find(|row| row.item == *cursor)?)))
    }

    /// How many windows and folders there are.
    pub fn count(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }

    /// Those with something awake by last use, and then the others by name. The cursor goes to the window before
    /// this one, so to open the panel and go is to go back and forth.
    pub fn sort(&mut self) {
        self.query.clear();
        for (session, is_line) in &mut self.sessions {
            *is_line = !session.is_awake();
        }
        self.sessions.sort_by_cached_key(|(session, is_line)| {
            let used = session.entries.iter().map(Entry::use_order).min();
            (*is_line, used.filter(|_| !is_line), session.name.to_lowercase(), session.name.clone())
        });
        self.arrange();
        self.cursor = self.before_this();
    }

    /// Takes the sessions as they are now, each where it was. A new one goes after those that are awake.
    pub fn follow(&mut self, now: Vec<Session>) {
        let mut now: Vec<_> = now.into_iter().map(Some).collect();
        let mut take = |is_it: &dyn Fn(&Session) -> bool| {
            now.iter_mut().find(|session| session.as_ref().is_some_and(is_it)).and_then(Option::take)
        };
        let mut kept: Vec<_> =
            self.sessions.iter().map(|(before, is_line)| (take(&|one| one.key == before.key), *is_line)).collect();
        // It may only have another name.
        for ((before, _), (after, _)) in self.sessions.iter().zip(&mut kept) {
            if after.is_none() {
                *after = take(&|one| before.entries.iter().any(|entry| one.has(entry.pane)));
            }
        }
        self.sessions = kept.into_iter().filter_map(|(session, is_line)| Some((session?, is_line))).collect();
        let place = self.sessions.iter().position(|(_, is_line)| *is_line).unwrap_or(self.sessions.len());
        self.sessions.splice(place..place, now.into_iter().flatten().map(|session| (session, false)));
        self.rearrange();
    }

    /// Those with no session.
    pub fn set_folders(&mut self, folders: Vec<PathBuf>) {
        if folders != self.folders {
            self.folders = folders;
            self.rearrange();
        }
    }

    /// Shows what this finds, with the cursor on the best. If it's empty that's all of it, as when it opened.
    pub fn look_for(&mut self, query: &str) {
        if query.trim() == self.query {
            return; // it stays where its user went
        }
        query.trim().clone_into(&mut self.query);
        self.arrange();
        self.cursor = if self.is_searching() { self.best() } else { self.before_this() };
    }

    pub const fn is_searching(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn point_to(&mut self, item: Item) {
        self.cursor = Some(item);
    }

    /// The same search again. The cursor stays on what it was, or near it.
    fn rearrange(&mut self) {
        let place = self.lines().iter().position(|line| self.cursor.as_ref().is_some_and(|one| line.contains(&one)));
        self.arrange();
        if self.chosen().is_none() {
            let lines = self.lines();
            let near = place.and_then(|place| lines.get(place.min(lines.len().saturating_sub(1))));
            self.cursor = near.and_then(|line| self.last_used(line)).or_else(|| self.best());
        }
    }

    fn arrange(&mut self) {
        let mut found: Vec<_> = self.sessions.iter().filter_map(|one| self.find_in(one)).collect();
        if self.is_searching() {
            found.extend(self.folders.iter().filter_map(|folder| self.find_folder(folder)));
            // It leaves alone those that match as well as each other. How far apart the letters are says less than
            // the order of the list, where the last used come first.
            found.sort_by_key(|((rank, [all, _]), group)| {
                let is_folder = matches!(group.rows[0].item, Item::Folder(_));
                (*rank, is_folder, *all)
            });
        }
        self.groups = found.into_iter().map(|(_, group)| group).collect();
    }

    /// What there is to show of a session.
    fn find_in(&self, (session, is_line): &(Session, bool)) -> Option<(Order, Group)> {
        let long = session.name.chars().count();
        let (mut lit, mut best) = (vec![], None::<Order>);
        let mut rows = vec![];
        for entry in &session.entries {
            let Entry { name, title, .. } = entry;
            let number = entry.digits();
            let Some(Match { order, hits }) =
                find(&self.query, &format!("{}:{number} {name} {title}", session.name), long)
            else {
                continue;
            };
            let part = |from: usize, to: usize| {
                hits.iter().filter(|hit| (from..to).contains(*hit)).map(|hit| hit - from).collect::<Vec<_>>()
            };
            let at_name = long + 2 + number.len();
            let at_title = at_name + name.chars().count() + 1;
            if best.is_none_or(|best| order < best) {
                (lit, best) = (part(0, long), Some(order));
            }
            let lit = Lit {
                number: part(long + 1, at_name - 1),
                name: part(at_name, at_title - 1),
                title: part(at_title, usize::MAX),
            };
            rows.push(Row { item: Item::Window(entry.pane), entry: entry.clone(), lit });
        }
        let is_line = *is_line && !self.is_searching();
        let asleep = !session.is_awake();
        Some((best?, Group { name: session.name.clone(), lit, asleep, is_line, rows }))
    }

    /// A window that is there wins over a session that isn't, unless its letters are all over the place.
    fn find_folder(&self, folder: &Path) -> Option<(Order, Group)> {
        let name = folder.file_name()?.to_string_lossy().into_owned();
        let Match { order: (rank, all), hits: lit } = find(&self.query, &name, name.chars().count())?;
        let entry = Entry { name: NEW.into(), ..Entry::default() };
        let row = Row { item: Item::Folder(folder.into()), entry, lit: Lit::default() };
        Some(((rank.max(Rank::Together), all), Group { name, lit, asleep: false, is_line: false, rows: vec![row] }))
    }

    /// The best of what was found: of the first session, the window that matches best. When they all do as well,
    /// because it's the session's name that did, the last used one that is awake and where the user isn't yet, or else
    /// where they are. One that sleeps wakes only if it's that or nothing.
    fn best(&self) -> Option<Item> {
        let first = self.groups.first()?;
        let rank = |row: &Row| {
            let Entry { name, title, .. } = &row.entry;
            let text = format!("{}:{} {name} {title}", first.name, row.entry.digits());
            find(&self.query, &text, first.name.chars().count()).map(|found| found.order)
        };
        let best = first.rows.iter().min_by_key(|row| (rank(row), row.entry.effort(), row.entry.use_order()));
        best.map(|row| row.item.clone())
    }

    /// What up and down go through: rows, and sessions with their windows side by side.
    fn lines(&self) -> Vec<Vec<&Item>> {
        let mut lines = vec![];
        for group in &self.groups {
            let mut items = group.rows.iter().map(|row| &row.item);
            if group.is_line {
                lines.push(items.collect());
            } else {
                lines.extend(items.by_ref().map(|item| vec![item]));
            }
        }
        lines
    }

    fn entries(&self) -> impl Iterator<Item = &Row> {
        self.groups.iter().flat_map(|group| &group.rows)
    }

    /// Of these, the one that somebody was in last, or the first.
    fn last_used(&self, line: &[&Item]) -> Option<Item> {
        let rows = self.entries().filter(|row| line.contains(&&row.item));
        rows.min_by_key(|row| row.entry.use_order()).map(|row| row.item.clone())
    }

    /// The window where the user was before the one that shows.
    fn before_this(&self) -> Option<Item> {
        let mut used: Vec<_> = self.entries().collect();
        used.sort_by_key(|row| row.entry.use_order());
        used.get(1).or_else(|| used.first()).map(|row| row.item.clone())
    }

    /// The window of this group that somebody was in last: where a click goes on what's said of all of them.
    pub fn last_used_in(&self, group: usize) -> Option<Item> {
        let items: Vec<_> = self.groups.get(group)?.rows.iter().map(|row| &row.item).collect();
        self.last_used(&items)
    }

    pub fn go(&mut self, step: Step) {
        let Some(cursor) = &self.cursor else { return };
        let lines = self.lines();
        let Some(line) = lines.iter().position(|line| line.contains(&cursor)) else { return };
        let last = lines.len() - 1;
        let to = |line: usize| self.last_used(&lines[line]);
        let next = match step {
            Step::Down(rows) => {
                let next = line.saturating_add_signed(rows).min(last);
                if next == line { None } else { to(next) }
            }
            Step::Right(windows) => {
                let at = lines[line].iter().position(|item| *item == cursor).unwrap_or(0);
                lines[line].get(at.saturating_add_signed(windows)).map(|item| (*item).clone())
            }
            Step::First => to(0),
            Step::Last => to(last),
            Step::Next | Step::Previous => {
                let all = lines.concat();
                let at = all.iter().position(|item| *item == cursor).unwrap_or(0);
                let next = if step == Step::Next { at + 1 } else { at + all.len() - 1 };
                Some(all[next % all.len()].clone())
            }
        };
        self.cursor = next.or_else(|| self.cursor.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `garden!9 code term*5`: a session, and its windows, `!` for those that are awake, with when somebody was
    /// there. The panes are numbered from `first`.
    fn session(first: u32, name: &str, windows: &[(&str, bool, u64)]) -> Session {
        let entry = |(index, (name, awake, visited)): (u32, &(&str, bool, u64))| Entry {
            pane: first + index,
            number: index as usize + 1,
            name: (*name).into(),
            awake: *awake,
            visited: *visited,
            ..Entry::default()
        };
        Session { key: name.into(), name: name.into(), entries: (0..).zip(windows).map(entry).collect() }
    }

    /// Two that nobody named look the same here, and the list knows them apart.
    #[test]
    fn plain_ones_are_found_by_what_runs_there_and_by_their_folder_and_stay_in_their_place() {
        let plain = |pane, program: &str, folder: &str, visited| {
            let mut session = session(pane, &format!("docs-{pane}"), &[(folder, true, visited)]);
            session.name = program.into();
            session.entries[0].number = 0;
            session
        };
        let mut rows = Rows::default();
        rows.follow(vec![plain(1, "zsh", "~/docs", 9), plain(2, "zsh", "~/site", 8), plain(3, "vim", "~/docs", 7)]);
        rows.sort();
        for (query, pane) in [("site", 2), ("vim", 3), ("zsh docs", 1), ("docs vim", 3)] {
            rows.look_for(query);
            assert_eq!(rows.cursor(), Some(&Item::Window(pane)), "{query}");
        }
        rows.look_for("si");
        let lit = &rows.chosen().unwrap().1.lit;
        assert_eq!((&lit.name[..], &lit.number[..]), (&[2, 3][..], &[][..]));
        rows.look_for("");
        rows.follow(vec![plain(3, "vim", "~/docs", 7), plain(2, "make", "~/site", 8), plain(1, "zsh", "~/docs", 9)]);
        assert_eq!(order(&rows), ["zsh", "make", "vim"], "whatever runs there now");
    }

    fn sessions() -> Vec<Session> {
        let mut sessions = vec![
            session(10, "attic", &[("code", false, 3), ("term", false, 4)]),
            session(20, "Barn", &[("code", false, 0), ("term", false, 0), ("pi", false, 0)]),
            session(30, "garden", &[("code", true, 50), ("term", false, 60), ("notes", true, 90)]),
            session(40, "garden-shed", &[("code", true, 70)]),
        ];
        sessions[2].entries[2].here = true;
        sessions
    }

    fn rows() -> Rows {
        let mut rows = Rows::default();
        rows.follow(sessions());
        rows.sort();
        rows
    }

    fn at(rows: &Rows) -> String {
        rows.chosen().map_or_default(|(group, row)| match &row.item {
            Item::Window(_) => format!("{}:{}", group.name, row.entry.number),
            Item::Folder(folder) => folder.display().to_string(),
        })
    }

    fn after(rows: &mut Rows, steps: &[Step]) -> Vec<String> {
        let walk = |step: &Step| {
            rows.go(*step);
            at(rows)
        };
        steps.iter().map(walk).collect()
    }

    fn order(rows: &Rows) -> Vec<String> {
        let name = |group: &Group| format!("{}{}", group.name, if group.is_line { " -" } else { "" });
        rows.groups().iter().map(name).collect()
    }

    #[test]
    fn awake_sessions_come_by_last_use_and_the_others_by_name() {
        assert_eq!(order(&rows()), ["garden", "garden-shed", "attic -", "Barn -"]);
    }

    #[test]
    fn it_opens_on_the_window_before_this_one() {
        assert_eq!(at(&rows()), "garden-shed:1");
        let mut alone = Rows::default();
        alone.follow(vec![session(1, "a", &[("code", true, 1)])]);
        alone.sort();
        assert_eq!(at(&alone), "a:1");
        alone.follow(vec![]);
        assert_eq!((at(&alone), alone.count()), (String::new(), 0));
        alone.go(Step::Next);
        alone.sort();
    }

    #[test]
    fn up_and_down_go_by_rows_and_sideways_only_where_windows_are_side_by_side() {
        let mut rows = rows();
        let walked =
            after(&mut rows, &[Step::Down(1), Step::Right(-1), Step::Right(-1), Step::Right(1), Step::Right(1)]);
        assert_eq!(walked, ["attic:2", "attic:1", "attic:1", "attic:2", "attic:2"], "first where somebody was last");
        assert_eq!(after(&mut rows, &[Step::Down(1), Step::Down(1)]), ["Barn:1"; 2], "nobody was ever there");
        assert_eq!(after(&mut rows, &[Step::First, Step::Right(1), Step::Down(-1)]), ["garden:1"; 3]);
        assert_eq!(
            after(&mut rows, &[Step::Down(2), Step::Down(99), Step::Down(-99)]),
            ["garden:3", "Barn:1", "garden:1"]
        );
    }

    #[test]
    fn tab_goes_to_the_next_window_as_the_list_reads() {
        let mut rows = rows();
        assert_eq!(at(&rows), "garden-shed:1");
        let walked = after(&mut rows, &[Step::Next; 9]);
        let wanted =
            ["attic:1", "attic:2", "Barn:1", "Barn:2", "Barn:3", "garden:1", "garden:2", "garden:3", "garden-shed:1"];
        assert_eq!(walked, wanted, "along a row, then the next one, and round");
        let back = after(&mut rows, &[Step::Previous; 9]);
        let wanted =
            ["garden:3", "garden:2", "garden:1", "Barn:3", "Barn:2", "Barn:1", "attic:2", "attic:1", "garden-shed:1"];
        assert_eq!(back, wanted, "into a row from below, on its last window");
        rows.set_folders(vec!["/x/code".into()]);
        rows.look_for("code");
        assert_eq!(at(&rows), "garden:1");
        let walked = after(&mut rows, &[Step::Next; 5]);
        assert_eq!(walked, ["garden-shed:1", "attic:1", "Barn:1", "/x/code", "garden:1"], "a folder where it shows");
        assert_eq!(after(&mut rows, &[Step::Previous; 2]), ["/x/code", "Barn:1"]);
    }

    #[test]
    fn a_search_gives_each_window_a_row_and_goes_to_the_best() {
        let mut rows = rows();
        for (query, wanted, count) in [
            ("shed", "garden-shed:1", 1),
            ("gar", "garden:1", 4), // the last used one where nobody is yet
            ("garden2", "garden:2", 1),
            ("bterm", "Barn:2", 1),
            ("pi", "Barn:3", 1),
            ("attic", "attic:2", 2),
            ("code", "garden:1", 4),
            ("term barn", "Barn:2", 1),
            ("nowhere", "", 0),
        ] {
            rows.look_for(query);
            assert_eq!((at(&rows).as_str(), rows.count()), (wanted, count), "{query}");
            assert!(rows.groups().iter().all(|group| !group.is_line));
        }
        rows.look_for("");
        assert_eq!((order(&rows).len(), rows.count(), at(&rows).as_str()), (4, 9, "garden-shed:1"));
    }

    #[test]
    fn the_name_of_a_session_wakes_a_window_only_if_nothing_else_is_there() {
        let best = |windows: &[(&str, bool, u64)], here: Option<usize>, query| {
            let mut yard = session(1, "yard", windows);
            if let Some(here) = here {
                yard.entries[here].here = true;
            }
            let mut rows = Rows::default();
            rows.follow(vec![yard]);
            rows.sort();
            rows.look_for(query);
            at(&rows)
        };
        let windows = [("zsh", true, 9), ("vim", false, 8), ("ssh", true, 3), ("top", true, 5)];
        assert_eq!(best(&windows, Some(0), "yard"), "yard:4", "the last one that is awake");
        assert_eq!(best(&windows, Some(3), "ya"), "yard:1");
        assert_eq!(best(&windows[..2], Some(0), "yard"), "yard:1", "here, and Enter only closes the panel");
        assert_eq!(best(&windows[..2], Some(0), "yard vim"), "yard:2", "it was asked for");
        assert_eq!(best(&windows[1..3], None, "yard"), "yard:2");
        assert_eq!(best(&[("zsh", false, 2), ("vim", false, 7)], None, "yard"), "yard:2", "all of it sleeps");
    }

    #[test]
    fn scattered_letters_find_the_last_used_session_first_and_its_closest_window() {
        let mut rows = Rows::default();
        rows.follow(vec![
            session(1, "a-tm", &[("x", false, 0)]),
            session(10, "attic", &[("time", true, 5), ("term", true, 4)]),
        ]);
        rows.sort();
        rows.look_for("atm");
        assert_eq!((order(&rows), at(&rows)), (vec!["attic".into(), "a-tm".into()], "attic:1".into()));
        rows.look_for("aterm");
        assert_eq!(at(&rows), "attic:2");
    }

    #[test]
    fn the_letters_found_are_told_part_by_part() {
        let mut all = sessions();
        all[0].entries[1].title = "a hill".into();
        let mut rows = Rows::default();
        rows.follow(all);
        rows.look_for("att 2 te hi");
        let group = &rows.groups()[0];
        let Lit { number, name, title } = &group.rows[0].lit;
        assert_eq!([&group.lit, number, name, title], [&vec![0, 1, 2], &vec![0], &vec![0, 1], &vec![2, 3]]);
    }

    #[test]
    fn a_folder_shows_only_in_a_search_and_after_the_windows_that_match() {
        let mut rows = rows();
        rows.set_folders(vec!["/x/term".into(), "/x/gate".into(), "/x/shed-2".into()]);
        assert_eq!(rows.count(), 9);
        rows.look_for("gate");
        assert_eq!((at(&rows).as_str(), rows.count()), ("/x/gate", 3), "before those with its letters here and there");
        rows.look_for("term");
        assert_eq!((at(&rows).as_str(), order(&rows).last().unwrap().as_str()), ("garden:2", "term"));
        rows.look_for("shed");
        assert_eq!(order(&rows), ["garden-shed", "shed-2"]);
        // What comes late moves nobody.
        rows.go(Step::Last);
        rows.set_folders(vec!["/x/ashed".into(), "/x/shed-2".into()]);
        assert_eq!((at(&rows).as_str(), rows.count()), ("/x/shed-2", 3));
    }

    #[test]
    fn rows_stay_where_they_are_whatever_happens_in_them() {
        let mut rows = rows();
        rows.go(Step::Last);
        let mut now = sessions();
        now[1].entries[1].awake = true;
        now[1].entries[1].visited = 100;
        now[2].entries.iter_mut().for_each(|entry| (entry.awake, entry.here) = (false, false));
        now[3].name = "shed".into();
        now.push(session(50, "new", &[("zsh", true, 101)]));
        rows.follow(now.clone());
        assert_eq!(order(&rows), ["garden", "shed", "new", "attic -", "Barn -"]);
        assert_eq!(at(&rows), "Barn:1", "and so does the cursor");
        rows.sort();
        assert_eq!(order(&rows), ["new", "Barn", "shed", "attic -", "garden -"]);
    }

    #[test]
    fn the_cursor_stays_near_a_window_that_ends() {
        let mut rows = rows();
        rows.go(Step::First);
        let mut now = sessions();
        now[2].entries.remove(0);
        rows.follow(now);
        assert_eq!(at(&rows), "garden:2");
        rows.follow(sessions().into_iter().take(2).collect());
        assert_eq!(at(&rows), "attic:2");
    }

    #[test]
    fn one_put_to_sleep_comes_after_those_that_are_awake() {
        let mut now = sessions();
        now[3].entries[0].awake = false;
        let mut rows = Rows::default();
        rows.follow(now);
        rows.sort();
        assert_eq!(at(&rows), "garden:1", "and to go back and forth doesn't wake it");
    }
}
