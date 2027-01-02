//! Paths written on the screen that lead to something on this machine. What is written is not trusted: it's only looked
//! for, and whoever shows it gets an address that names exactly that.

use std::{
    ffi::OsString,
    fmt::Write,
    io,
    ops::Range,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use libghostty_vt::{
    Terminal,
    error::{Error, Result},
    point::{Coordinate, Point},
    screen::CellWide,
};
use sofya_wire::Link;

use crate::words::{EDGES, found, without_punctuation};

/// How long the shell may wait for a disk, such as one of a network that is gone.
const PATIENCE: Duration = Duration::from_millis(100);
/// Words of a name with spaces, and other ways to read what is written.
const WORDS: usize = 16;
const WAYS: usize = 64;
/// What may come right before a path in a word, as in `(a.rs)`, `[text](a.rs)`, `--out=a.rs` or `@a.rs`.
const BEFORE: [char; 5] = ['(', '[', '*', '=', '@'];
const STARTS: [&str; 4] = ["/", "~/", "./", "../"];
const QUOTES: [char; 3] = ['"', '\'', '`'];

/// A way to read the text around a place: what the path would be, and where it's written, with the line after it.
#[derive(Debug, PartialEq, Eq)]
struct Way {
    path: String,
    line: Option<u32>,
    at: Range<usize>,
}

/// The text of the rows that were one line before it wrapped, as far as they are in view: each character, its first
/// cell and the one after its last. And which of them is at the place.
struct Line {
    text: Vec<char>,
    cells: Vec<Range<u32>>,
    at: usize,
}

/// Takes some paths, and answers which of them is the first that exists.
type Thread = (Sender<Vec<PathBuf>>, Receiver<Option<usize>>);

/// Looks for files on a thread of its own, so that a disk that hangs holds no shell.
#[derive(Default)]
pub struct Looker {
    thread: Option<Thread>,
    /// What was asked last, if that answer didn't come yet.
    owed: Option<Vec<PathBuf>>,
}

impl Looker {
    /// The path at this column and row of the view, if something is there. A relative one is looked for in these
    /// folders.
    pub fn link(&mut self, terminal: &Terminal<'_>, at: [u16; 2], folders: &[PathBuf]) -> Result<Option<Link>> {
        let Some(line) = line(terminal, at)? else { return Ok(None) };
        let home = std::env::home_dir();
        let (mut ways, mut paths) = (vec![], vec![]);
        for way in read(&line.text, line.at) {
            for path in places(&way.path, home.as_deref(), folders) {
                paths.push(path);
                ways.push((way.at.clone(), way.line));
            }
        }
        let Some(index) = self.first(&paths) else { return Ok(None) };
        let Some((path, (at, number))) = paths.get(index).zip(ways.get(index)) else { return Ok(None) };
        let cells = line.cells.get(at.clone()).and_then(|cells| Some((cells.first()?.start, cells.last()?.end)));
        Ok(cells.map(|(first, end)| found(address(path, *number), first, end - first, terminal.cols().unwrap_or(1))))
    }

    /// The address of a file that a program gave to its text, if what it names is there and on this machine, as for a
    /// path in the text.
    pub fn vetted(&mut self, link: &Link) -> Option<Link> {
        let host = link.address.strip_prefix("file://")?.split('/').next()?;
        let own = rustix::system::uname();
        let is_own =
            ["", "localhost"].contains(&host) || own.nodename().to_bytes().eq_ignore_ascii_case(host.as_bytes());
        let (path, number) = sofya_panes::address::place(&link.address).filter(|_| is_own)?;
        let paths = [Some(path).filter(|path| !goes_elsewhere(path))?];
        self.first(&paths)?;
        Some(Link { address: address(&paths[0], number), ..*link })
    }

    /// The first of these that exists. None too if that can't be known soon.
    fn first(&mut self, paths: &[PathBuf]) -> Option<usize> {
        if paths.is_empty() {
            return None;
        }
        if self.thread.is_none() {
            self.thread = begin().ok(); // without a thread there are no links, and the shell goes on
        }
        let (ask, answers) = self.thread.as_ref()?;
        if let Some(owed) = &self.owed {
            let late = answers.try_recv().ok()?;
            let is_the_same = owed == paths;
            self.owed = None;
            if is_the_same {
                return late; // a slow disk isn't asked for ever
            }
        }
        ask.send(paths.to_vec()).ok()?;
        let answer = answers.recv_timeout(PATIENCE);
        self.owed = answer.is_err().then(|| paths.to_vec());
        answer.ok().flatten()
    }
}

fn begin() -> io::Result<Thread> {
    let (ask, asked) = mpsc::channel::<Vec<PathBuf>>();
    let (tell, answers) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        for paths in asked {
            if tell.send(paths.iter().position(|path| path.exists())).is_err() {
                return;
            }
        }
    })?;
    Ok((ask, answers))
}

/// None outside of the view.
fn line(terminal: &Terminal<'_>, [col, row]: [u16; 2]) -> Result<Option<Line>> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    if col >= cols || row >= rows {
        return Ok(None);
    }
    let cell = |x: u16, y: u16| terminal.grid_ref(Point::Viewport(Coordinate { x, y: y.into() }));
    let goes_on = |y: u16| cell(0, y)?.row()?.is_wrapped();
    let (mut first, mut last) = (row, row);
    while first > 0 && goes_on(first - 1)? {
        first -= 1;
    }
    while last + 1 < rows && goes_on(last)? {
        last += 1;
    }
    let mut line = Line { text: vec![], cells: vec![], at: 0 };
    let mut buffer = ['\0'; 16];
    for y in first..=last {
        for x in 0..cols {
            let cell = cell(x, y)?;
            let index = u32::from(y) * u32::from(cols) + u32::from(x);
            let wide = cell.cell()?.wide()?;
            if wide == CellWide::SpacerTail
                && let Some(before) = line.cells.last_mut()
            {
                before.end = index + 1;
            }
            if (x, y) == (col, row) {
                line.at = line.text.len().saturating_sub(usize::from(wide == CellWide::SpacerTail));
            }
            if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                continue;
            }
            let length = match cell.graphemes(&mut buffer) {
                Err(Error::OutOfSpace { .. }) => 0, // no name has so many accents
                length => length?,
            };
            let letters = buffer.get(..length).filter(|letters| !letters.is_empty()).unwrap_or(&[' ']);
            line.text.extend(letters);
            line.cells.extend(letters.iter().map(|_| index..index + 1));
        }
    }
    Ok(Some(line))
}

/// The ways to read the text around this place as a path, the longest first.
fn read(text: &[char], at: usize) -> Vec<Way> {
    let mut ways = vec![];
    for at in [quoted(text, at), spaced(text, at), word(text, at)].into_iter().flatten() {
        add(text, at, &mut ways);
    }
    ways.retain(|way| way.at.contains(&at));
    ways.truncate(WAYS);
    ways
}

/// What is between two quotes of the same kind.
fn quoted(text: &[char], at: usize) -> Vec<Range<usize>> {
    let between = |quote: char| {
        let start = text.get(..at)?.iter().rposition(|letter| *letter == quote)? + 1;
        let end = at + text.get(at..)?.iter().position(|letter| *letter == quote)?;
        Some(start..end)
    };
    QUOTES.into_iter().filter_map(between).collect()
}

/// From the last word that surely begins a path up to the end of each word after the place. One space is part of a name,
/// and two are a gap, as in a table.
fn spaced(text: &[char], at: usize) -> Vec<Range<usize>> {
    let is_gap = |index: usize| {
        let letter = letter(text, index);
        letter.is_none_or(|letter| letter != ' ' && EDGES.contains(&letter))
            || (letter == Some(' ') && letter == self::letter(text, index + 1))
    };
    let begins = |index: &usize| {
        let is_first = index.checked_sub(1).is_none_or(|before| {
            letter(text, before).is_none_or(|letter| EDGES.contains(&letter) || BEFORE.contains(&letter))
        });
        is_first
            && STARTS.iter().any(|start| start.chars().enumerate().all(|(n, one)| letter(text, index + n) == Some(one)))
    };
    let Some(start) = (0..=at).rev().take_while(|index| !is_gap(*index)).find(begins) else { return vec![] };
    let mut ends = vec![];
    for end in at + 1..=text.len() {
        if is_gap(end) || letter(text, end) == Some(' ') {
            ends.push(start..end);
        }
        if is_gap(end) || ends.len() == WORDS {
            break;
        }
    }
    ends.reverse();
    ends
}

/// The word there, and what is left of it after each character that may come before a path. A space after a \ is part
/// of it.
fn word(text: &[char], at: usize) -> Vec<Range<usize>> {
    let is_edge = |index: usize| match letter(text, index) {
        Some(' ') => index.checked_sub(1).and_then(|before| letter(text, before)) != Some('\\'),
        Some(letter) => EDGES.contains(&letter),
        None => true,
    };
    if is_edge(at) {
        return vec![];
    }
    let start = (0..at).rev().take_while(|index| !is_edge(*index)).last().unwrap_or(at);
    let end = (at..text.len()).find(|index| is_edge(*index)).unwrap_or(text.len());
    let after = (start..at).filter(|index| letter(text, *index).is_some_and(|letter| BEFORE.contains(&letter)));
    std::iter::once(start).chain(after.map(|index| index + 1)).map(|start| start..end).collect()
}

fn letter(text: &[char], index: usize) -> Option<char> {
    text.get(index).copied()
}

/// Reads this part as it is, without the sentence around it, and up to a colon, as in `main.rs:12:5`.
fn add(text: &[char], at: Range<usize>, ways: &mut Vec<Way>) {
    let Some(whole) = text.get(at.clone()).map(|text| text.iter().collect::<String>()) else { return };
    let mut push = |path: &str, line: Option<u32>, length: usize| {
        let way = |path: String| Way { path, line, at: at.start..at.start + length };
        if path.contains('\\') {
            ways.push(way(path.replace('\\', "")));
        }
        ways.push(way(path.into()));
    };
    let count = |text: &str| text.chars().count();
    push(&whole, None, count(&whole));
    let bare = without_punctuation(&whole);
    if bare != whole {
        push(bare, None, count(bare));
    }
    if let Some((path, mut rest)) = bare.split_once(':') {
        // The line and the column are part of the link.
        let mut length = count(path);
        let line = rest.split(|letter: char| !letter.is_ascii_digit()).next().and_then(|line| line.parse().ok());
        for _ in 0..2 {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                break;
            }
            length += 1 + digits;
            let Some(next) = rest.get(digits..).and_then(|rest| rest.strip_prefix(':')) else { break };
            rest = next;
        }
        push(path, line.filter(|line| *line > 0), length);
    }
}

/// Where this path may lead. Nowhere if it names nothing by itself, as `..`, or would have the system go to another
/// machine by looking: `/net/HOST` does that on some.
fn places(path: &str, home: Option<&Path>, folders: &[PathBuf]) -> Vec<PathBuf> {
    if !path.chars().any(char::is_alphanumeric) {
        return vec![];
    }
    let found = match path.strip_prefix("~/") {
        Some(rest) => home.map(|home| home.join(rest)).into_iter().collect(),
        None if path.starts_with('/') => vec![path.into()],
        None => {
            // `git diff` writes one of these before each path.
            let in_diff = path.strip_prefix("a/").or_else(|| path.strip_prefix("b/"));
            let from = |path: &str| folders.iter().map(|folder| folder.join(path)).collect::<Vec<_>>();
            [from(path.trim_start_matches("./")), in_diff.map_or_default(from)].concat()
        }
    };
    found.into_iter().filter(|path: &PathBuf| path.is_absolute() && !goes_elsewhere(path)).collect()
}

fn goes_elsewhere(path: &Path) -> bool {
    let mut names: Vec<OsString> = vec![];
    for part in path.components() {
        match part {
            Component::ParentDir => drop(names.pop()),
            Component::Normal(name) => names.push(name.into()),
            _ => {}
        }
    }
    names.first().is_some_and(|name| name.eq_ignore_ascii_case("net"))
}

/// The path as an address, with each byte that isn't plain as its number, and the line as others write it there too.
fn address(path: &Path, line: Option<u32>) -> String {
    let mut address = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(byte) {
            address.push(char::from(*byte));
        } else {
            let _ = write!(address, "%{byte:02X}"); // writing to a string can't fail
        }
    }
    if let Some(line) = line {
        let _ = write!(address, "#{line}");
    }
    address
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink, time::Instant};

    use super::*;

    /// A folder with these files, which goes at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder = std::env::temp_dir().join(format!("sofya-paths-{name}-{}", std::process::id()));
            for file in files {
                let file = folder.join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "").unwrap();
            }
            Self(folder)
        }

        /// What is found in this output, on a screen of 40 columns: the path in the folder, where it begins, and its
        /// cells.
        fn find(&self, output: &str, at: [u16; 2]) -> Option<(String, [u16; 2], u16)> {
            let mut terminal = Terminal::new(40, 6).unwrap();
            terminal.vt_write(output.as_bytes());
            let link = Looker::default().link(&terminal, at, std::slice::from_ref(&self.0)).unwrap()?;
            let path = link.address.strip_prefix(&address(&self.0, None)).unwrap().trim_start_matches('/').to_owned();
            Some((path, link.start, link.cells))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_path_is_found_if_it_is_there_without_the_sentence_around_it() {
        let folder = Folder::new("plain", &["src/main.rs", "Makefile", "@types/node", "node"]);
        let found = |path: &str, start, cells| Some((path.to_owned(), [start, 0], cells));
        assert_eq!(folder.find("see src/main.rs.", [6, 0]), found("src/main.rs", 4, 11));
        assert_eq!(folder.find("see src/main.rs.", [1, 0]), None);
        assert_eq!(folder.find("see src/main.rs.", [15, 0]), None, "the point");
        assert_eq!(folder.find("see src/gone.rs.", [6, 0]), None);
        assert_eq!(folder.find("(./src/main.rs)", [6, 0]), found("src/main.rs", 1, 13));
        assert_eq!(folder.find("[it](src/main.rs)", [6, 0]), found("src/main.rs", 5, 11));
        assert_eq!(folder.find("**src/main.rs**", [6, 0]), found("src/main.rs", 2, 11));
        assert_eq!(folder.find("--out=src/main.rs", [9, 0]), found("src/main.rs", 6, 11));
        assert_eq!(folder.find("@src/main.rs", [9, 0]), found("src/main.rs", 1, 11));
        assert_eq!(folder.find("@types/node", [9, 0]), found("%40types/node", 0, 11));
        assert_eq!(folder.find("Makefile  src", [2, 0]), found("Makefile", 0, 8));
        assert_eq!(folder.find("Makefile  src", [11, 0]), found("src", 10, 3));
        assert_eq!(folder.find("+++ b/src/main.rs", [9, 0]), found("src/main.rs", 4, 13));
        for nothing in ["..", ".", "/", "//", "-"] {
            assert_eq!(folder.find(nothing, [0, 0]), None, "{nothing}");
        }
    }

    #[test]
    fn the_line_after_a_path_is_part_of_the_link_and_what_comes_then_is_not() {
        let folder = Folder::new("line", &["a.rs", "b:7"]);
        let found = |path: &str, cells| Some((path.to_owned(), [0, 0], cells));
        assert_eq!(folder.find("a.rs:12", [5, 0]), found("a.rs#12", 7));
        assert_eq!(folder.find("a.rs:12:5: unused", [8, 0]), found("a.rs#12", 9));
        assert_eq!(folder.find("a.rs:12:fn main()", [2, 0]), found("a.rs#12", 7));
        assert_eq!(folder.find("a.rs:0", [2, 0]), found("a.rs", 6));
        assert_eq!(folder.find("a.rs:12:fn main()", [9, 0]), None);
        assert_eq!(folder.find("a.rs: it's old", [2, 0]), found("a.rs", 4));
        assert_eq!(folder.find("b:7", [2, 0]), found("b%3A7", 3));
    }

    #[test]
    fn a_name_may_have_spaces_and_letters_that_take_two_cells() {
        let folder = Folder::new("odd", &["a b.png", "às 10.png", "漢字.md", "-rf", "$(x).md"]);
        let found = |path: &str, start, cells| Some((path.to_owned(), [start, 0], cells));
        assert_eq!(folder.find("see './a b.png' now", [9, 0]), found("a%20b.png", 5, 9));
        assert_eq!(folder.find("see \"a b.png\" now", [7, 0]), found("a%20b.png", 5, 7));
        assert_eq!(folder.find("see a\\ b.png now", [8, 0]), found("a%20b.png", 4, 8));
        assert_eq!(folder.find("in ./a b.png, see", [8, 0]), found("a%20b.png", 3, 9));
        assert_eq!(folder.find("in ./a  b.png", [4, 0]), None, "a gap");
        assert_eq!(folder.find("./às 10.png now", [4, 0]), found("%C3%A0s%2010.png", 0, 11));
        assert_eq!(folder.find("(漢字.md)", [2, 0]), found("%E6%BC%A2%E5%AD%97.md", 1, 7));
        assert_eq!(folder.find("rm -rf", [4, 0]), found("-rf", 3, 3));
        assert_eq!(folder.find("`$(x).md`", [2, 0]), found("%24%28x%29.md", 1, 7));
    }

    #[test]
    fn a_path_goes_on_in_the_next_row_of_the_same_line() {
        let folder = Folder::new("rows", &["a-long-folder/with-a-file-of-a-long-name.txt"]);
        let found = Some(("a-long-folder/with-a-file-of-a-long-name.txt".to_owned(), [4, 0], 44));
        let output = "see a-long-folder/with-a-file-of-a-long-name.txt";
        assert_eq!(folder.find(output, [3, 1]), found);
        assert_eq!(folder.find(output, [30, 0]), found);
        assert_eq!(folder.find("see a-long-folder/\r\nwith-a-file-of-a-long-name.txt", [3, 1]), None);
    }

    #[test]
    fn an_absolute_path_and_one_from_the_home_need_no_folder() {
        let (home, folders) = (Path::new("/home/me"), [PathBuf::from("/a"), "/b".into()]);
        let places = |path: &str| places(path, Some(home), &folders);
        assert_eq!(places("~/x"), [PathBuf::from("/home/me/x")]);
        assert_eq!(places("/x"), [PathBuf::from("/x")]);
        assert_eq!(places("./x"), [PathBuf::from("/a/x"), "/b/x".into()]);
        let nowhere = super::places("x", None, &["a".into()]);
        assert_eq!(
            nowhere,
            [""; 0].map(PathBuf::from),
            "from the folder of the server, which is no folder of the shell"
        );
        for elsewhere in ["/net/host/x", "/x/../net/host", "//net/host", "/NET/host", "~/../../net/host"] {
            assert!(places(elsewhere).is_empty(), "{elsewhere}");
        }
    }

    /// As a folder of a server that went away.
    #[test]
    fn a_disk_that_hangs_holds_the_shell_only_once_and_for_a_moment() {
        let (ask, asked) = mpsc::channel::<Vec<PathBuf>>();
        let (tell, answers) = mpsc::channel();
        let (over, ends) = mpsc::channel();
        // On a thread, or a wait without an end would hang this test too.
        thread::spawn(move || {
            let mut looker = Looker { thread: Some((ask, answers)), owed: None };
            let [there, other] = ["/there", "/other"].map(|path| [PathBuf::from(path)]);
            let begun = Instant::now();
            assert_eq!(looker.first(&there), None);
            assert!(begun.elapsed() >= PATIENCE);
            for _ in 0..20 {
                assert_eq!(looker.first(&there), None);
            }
            assert_eq!(asked.try_iter().count(), 1, "nobody asks while it hangs");
            tell.send(Some(0)).unwrap();
            assert_eq!(looker.first(&there), Some(0), "late, and still the answer to this");
            assert_eq!(looker.first(&there), None);
            tell.send(Some(0)).unwrap();
            thread::spawn(move || asked.iter().for_each(|_| tell.send(None).unwrap_or_default()));
            assert_eq!(looker.first(&other), None, "that answer was to what is no longer asked");
            over.send(()).unwrap();
        });
        ends.recv_timeout(Duration::from_secs(10)).expect("it ends, and as above");
    }

    /// Many machines have no `/net`, where nothing would tell this from a file that isn't there.
    #[test]
    fn nobody_looks_for_what_a_program_links_to_on_another_machine() {
        let (ask, asked) = mpsc::channel::<Vec<PathBuf>>();
        let (tell, answers) = mpsc::channel();
        let mut looker = Looker { thread: Some((ask, answers)), owed: None };
        let mut vetted = |address: &str| {
            tell.send(Some(0)).unwrap();
            let link = looker.vetted(&Link { address: address.into(), start: [0, 0], cells: 1 });
            (link.map(|link| link.address), asked.try_iter().count())
        };
        assert_eq!(vetted("file:///a"), (Some("file:///a".into()), 1));
        for elsewhere in ["file:///net/host/x", "file:///a/../net/host/x", "file:///%6Eet/host/x", "file://other/a"] {
            assert_eq!(vetted(elsewhere), (None, 0), "{elsewhere}");
        }
    }

    #[test]
    fn a_link_to_nothing_is_none() {
        let folder = Folder::new("gone", &["there"]);
        symlink("nowhere", folder.0.join("gone")).unwrap();
        assert_eq!(folder.find("gone there", [0, 0]), None);
        assert!(folder.find("gone there", [6, 0]).is_some());
    }
}
