//! What a window on another machine asks of the sessions here. `sofya relay --orders` reads one JSON line for each
//! order, and answers in its news. The relay runs anyway, and a new ssh for each command would take longer.
//!
//! The other side may be another build, so fields are only ever added.

use std::{
    collections::BTreeSet,
    env,
    io::{self, BufRead},
    path::PathBuf,
    thread::{self, JoinHandle},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sofya_panes::{Closings, Former, List, Pane, Spot, free_session, name_after, text};

use crate::{come::receive, look::open_beside};

/// Windows go by their number, whatever their session is called by then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    /// Does nothing: it only asks whether somebody still answers.
    Answer,
    Visit(u32),
    /// An empty name takes the name away.
    NameWindow(u32, String),
    NameSession(u32, String),
    Swap(u32, u32),
    /// Moves it after the last of these, in its session.
    MoveAfter(u32, Vec<u32>),
    Sleep(u32),
    End(u32),
    /// Its tab was closed. It ends if nobody would miss it: see `List::close_plain`.
    Close(u32),
    /// The same for a window that the tab showed earlier. One that sleeps stays: its user may want it later.
    LetGo(u32),
    /// The user of that app closed this one alone, out of a split window: see `List::close_split`. What a tab had is
    /// closed by other orders, and those that a build before splits sends never end a shell that shows with others.
    CloseSplit(u32, String),
    /// As `Close`, or as `LetGo` if it's false, for the whole window of this one: see `List::close_window`.
    CloseWindow(u32, bool),
    /// A new shell beside another, in this folder or else in that of the other. The answer has its number.
    Split(Spot, #[serde(with = "text::path")] Option<PathBuf>),
    /// Opens a file beside a shell. The answer has the number of what shows it.
    Look(Look),
    /// Takes a window, or a shell of one, to a place beside another, also of another session. The answer has its number.
    Join(u32, Spot),
    /// Makes a shell of a split window a window of its own, the last of its session. The answer has its number.
    Break(u32),
    /// Makes this one a session of its own.
    Alone(u32),
    /// These two of a window change places.
    Exchange(u32, u32),
    /// How much of the room is at the left of the line between these two panes, or above it.
    Share(u32, u32, f64),
    /// What showed together with the second of these, which ended, begins again beside the first: see `List::regrow`.
    Regrow(u32, u32, Former),
    /// All the windows here that have a tab in that app: see `List::note_tabs`. It comes before those to close.
    Have {
        app: String,
        windows: BTreeSet<u32>,
    },
    /// A new window, which sleeps until somebody shows it. The answer has its number.
    Begin(Beginning),
    /// Somebody typed `sofya` in an ssh, and this is the window that shows it: see `come.rs`. The answer has the window
    /// that they asked for, if they named one, or a new one if this `begins` it.
    Come {
        token: String,
        begins: bool,
    },
    /// The user went on to another machine from the ssh in this window. It's out of sight until they are back, or until
    /// whoever sent this leaves. See `List::cover`.
    Cover(u32, bool),
    /// The same after a cut connection. A window that somebody used meanwhile stays in sight: see `List::cover_again`.
    CoverAgain(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub beside: u32,
    /// There's room for one more there. Without it, only what shows another file can make some.
    pub has_room: bool,
    #[serde(with = "text::path")]
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beginning {
    /// In this folder, or else in the folder of `like`, or in the user's home.
    #[serde(with = "text::path")]
    pub folder: Option<PathBuf>,
    pub like: Option<u32>,
    /// In the session of that window, instead of a new one.
    pub beside: bool,
    /// A new session with this name. An older build ignores it, and makes one without a name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ordered<T = Order> {
    /// Chosen by whoever asks, and repeated in the answer.
    pub id: u64,
    pub order: T,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub id: u64,
    pub pane: Option<u32>,
    /// What went wrong. None if it's done.
    pub wrong: Option<String>,
}

/// Does each order until the input ends, and tells how it went. An empty line only says that somebody is there.
pub fn obey(list: &List, from: impl BufRead, tell: &(impl Fn(Answer) + Clone + Send + 'static)) -> io::Result<()> {
    let mut endings: Vec<JoinHandle<()>> = vec![];
    let mut closings = Closings::default();
    let mut covered = BTreeSet::new();
    let mut ended = Ok(());
    for line in from.lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                ended = Err(error);
                break;
            }
        };
        // An order that only a later build knows is skipped.
        let Ok(Ordered { id, order }) = serde_json::from_str::<Ordered<Value>>(&line) else { continue };
        let answer = move |done: io::Result<Option<u32>>| match done {
            Ok(pane) => Answer { id, pane, wrong: None },
            Err(error) => Answer { id, pane: None, wrong: Some(error.to_string()) },
        };
        match serde_json::from_value(order) {
            Err(_) => tell(answer(Err(io::Error::other("the Sofya there is older, and doesn't know how to do that")))),
            // This one takes a while, and nobody waits for it.
            Ok(order @ Order::CloseSplit(..)) => {
                let (list, tell, closing) = (list.clone(), tell.clone(), closings.begin());
                endings.push(thread::spawn(move || {
                    let done = follow(&list, order);
                    drop(closing);
                    tell(answer(done));
                }));
            }
            Ok(order @ (Order::Close(_) | Order::LetGo(_) | Order::CloseWindow(..))) => {
                let (list, tell, before) = (list.clone(), tell.clone(), closings.clone());
                endings.push(thread::spawn(move || {
                    before.wait(|| false);
                    tell(answer(follow(&list, order)));
                }));
            }
            Ok(order) => {
                match order {
                    Order::Cover(number, true) | Order::CoverAgain(number) => drop(covered.insert(number)),
                    Order::Cover(number, false) => drop(covered.remove(&number)),
                    _ => {}
                }
                tell(answer(follow(list, order)));
            }
        }
    }
    // What an app sends last, as it leaves, is what to close. So that has to finish.
    for ending in endings {
        let _ = ending.join(); // one that panicked said so
    }
    // Whoever covered these is gone and could no longer show them. If only the connection was cut, the app may be back
    // by another, and covers them again there.
    for number in covered {
        list.let_show(number)?;
    }
    ended
}

fn follow(list: &List, order: Order) -> io::Result<Option<u32>> {
    match order {
        Order::Answer => {}
        Order::Visit(number) => drop(list.visit(number)?),
        Order::NameWindow(number, name) => drop(list.name_window(number, &name)?),
        Order::NameSession(number, name) => name_session(list, number, &name)?,
        Order::Swap(one, other) => drop(list.swap(one, other)?),
        Order::MoveAfter(number, left) => drop(list.move_after(number, &left)?),
        Order::Sleep(number) => drop(list.sleep(number)?),
        Order::End(number) => list.kill(number)?,
        Order::Close(number) => close(list, number, true)?,
        Order::LetGo(number) => close(list, number, false)?,
        Order::CloseSplit(number, app) => drop(list.close_split(number, &app, || false)?),
        Order::CloseWindow(number, asleep_too) => drop(list.close_window(number, asleep_too, || false)?),
        Order::Split(spot, folder) => return split(list, spot, folder).map(Some),
        Order::Look(look) => return open_beside(list, look).map(Some),
        Order::Join(number, spot) => {
            list.set_splits_aside()?;
            list.join(number, spot)?.map_err(io::Error::other)?;
            return Ok(Some(number));
        }
        Order::Exchange(one, other) => list.exchange(one, other)?.map_err(io::Error::other)?,
        Order::Share(one, other, share) => list.share(one, other, share)?.map_err(io::Error::other)?,
        Order::Break(number) => {
            list.break_off(number)?.map_err(io::Error::other)?;
            return Ok(Some(number));
        }
        Order::Alone(number) => {
            list.set_splits_aside()?;
            list.alone(number)?.map_err(io::Error::other)?;
            return Ok(Some(number));
        }
        Order::Regrow(number, old, former) => drop(regrow(list, number, old, &former)?),
        Order::Have { app, windows } => list.note_tabs(&app, &windows)?,
        Order::Begin(beginning) => return begin(list, &beginning).map(Some),
        Order::Come { token, begins } => return receive(list, &token, begins),
        Order::Cover(number, is_covered) => cover(list, number, is_covered)?,
        Order::CoverAgain(number) => cover_again(list, number)?,
    }
    Ok(None)
}

fn name_session(list: &List, number: u32, name: &str) -> io::Result<()> {
    let find = |panes: Vec<Pane>| panes.into_iter().find(|pane| pane.number == number);
    let Some(pane) = find(list.read()?) else { return Ok(()) };
    let named = if name.is_empty() {
        let mut others = list.read()?;
        others.retain(|other| other.session != pane.session);
        list.unname_session(&pane.session, &free_session(&name_after(pane.folder.as_deref()), &others))?
    } else {
        if name != pane.session {
            list.free_name(name)?;
        }
        list.rename_session(&pane.session, name)?
    };
    named.map_err(io::Error::other)
}

/// Hides a window whose user went on to another machine, or shows it again. A hidden one ends with its ssh, since
/// nobody would see what's left.
///
/// # Errors
/// When the list can't be read or changed.
pub fn cover(list: &List, number: u32, is_covered: bool) -> io::Result<()> {
    if list.cover(number, is_covered)? && is_covered { end_after_ssh(list, number) } else { Ok(()) }
}

/// Hides it again after a cut connection, unless somebody used it since.
///
/// # Errors
/// As `cover`.
pub fn cover_again(list: &List, number: u32) -> io::Result<()> {
    if list.cover_again(number)? { end_after_ssh(list, number) } else { Ok(()) }
}

fn end_after_ssh(list: &List, number: u32) -> io::Result<()> {
    let list = list.clone();
    let ends = move || {
        if let Err(error) = list.end_after_ssh(number) {
            eprintln!("%{number} stays, though its ssh is over: {error}");
        }
    };
    thread::Builder::new().name("covered".into()).spawn(ends).map(drop)
}

/// Never gives up before `List::close` does.
fn close(list: &List, number: u32, asleep_too: bool) -> io::Result<()> {
    list.close(number, asleep_too, || false).map(drop)
}

/// Opens a shell beside another, asleep until somebody shows it.
///
/// # Errors
/// When the list can't be read or changed, or that one can't be split.
pub fn split(list: &List, spot: Spot, folder: Option<PathBuf>) -> io::Result<u32> {
    let like = || list.read().ok()?.into_iter().find(|pane| pane.number == spot.of);
    let folder = folder.filter(|folder| folder.is_dir()).or_else(|| list.folder_of(&like()?)).or_else(env::home_dir);
    list.set_splits_aside()?; // only a person asks for this, in an app or in `attach`
    let pane = list.split(spot, |_| Pane { folder, ..Pane::default() })?;
    pane.map(|pane| pane.number).map_err(io::Error::other)
}

/// Begins again what showed together with a shell, each in the folder that it had: see `List::regrow`.
///
/// # Errors
/// As `List::regrow`.
pub fn regrow(list: &List, number: u32, old: u32, former: &Former) -> io::Result<Vec<(u32, u32)>> {
    let folder = |folder: Option<&str>| folder.map(PathBuf::from).filter(|folder| folder.is_dir());
    list.regrow(number, old, former, |was| Pane { folder: folder(was).or_else(env::home_dir), ..Pane::default() })
}

pub fn begin(list: &List, Beginning { folder, like, beside, name }: &Beginning) -> io::Result<u32> {
    let panes = list.read()?;
    let like = like.and_then(|like| panes.iter().find(|pane| pane.number == like));
    let folder = folder.clone().or_else(|| like.and_then(|like| list.folder_of(like)));
    let folder = folder.filter(|folder| folder.is_dir()).or_else(env::home_dir);
    let beside = like.filter(|_| *beside).map(|like| like.session.clone());
    let pane = list.add(|panes| {
        let automatic = || free_session(&name_after(folder.as_deref()), panes);
        let named = name.as_ref().map(|name| free_session(name, panes));
        let automatic = (beside.is_none() && named.is_none()).then(automatic);
        let session = beside.or(named).or_else(|| automatic.clone()).unwrap_or_default();
        let pane = Pane { session, automatic, folder: folder.clone(), ..Pane::default() };
        Ok::<_, io::Error>(pane)
    })?;
    Ok(pane.number)
}

#[cfg(test)]
mod tests {
    use sofya_panes::Side;

    use super::*;

    /// The other side may be another build, so these lines may only gain fields.
    #[test]
    fn what_a_line_says_stays_as_it_is() {
        let shape = serde_json::from_str(r#"{"down":0.5,"first":1,"second":2}"#).unwrap();
        let former = Former { shape, folders: [(1, "/a".into())].into() };
        for (order, line) in [
            (Order::Answer, r#""Answer""#),
            (Order::Visit(1), r#"{"Visit":1}"#),
            (Order::NameWindow(1, "a".into()), r#"{"NameWindow":[1,"a"]}"#),
            (Order::NameSession(1, "a".into()), r#"{"NameSession":[1,"a"]}"#),
            (Order::Swap(1, 2), r#"{"Swap":[1,2]}"#),
            (Order::MoveAfter(1, vec![2, 3]), r#"{"MoveAfter":[1,[2,3]]}"#),
            (Order::Sleep(1), r#"{"Sleep":1}"#),
            (Order::End(1), r#"{"End":1}"#),
            (Order::Close(1), r#"{"Close":1}"#),
            (Order::LetGo(1), r#"{"LetGo":1}"#),
            (Order::CloseSplit(1, "a1".into()), r#"{"CloseSplit":[1,"a1"]}"#),
            (Order::CloseWindow(1, true), r#"{"CloseWindow":[1,true]}"#),
            (
                Order::Split(Spot { of: 1, whole: false, with: None, side: Side::Right, share: 0.5 }, None),
                r#"{"Split":[{"of":1,"whole":false,"side":"Right","share":0.5},null]}"#,
            ),
            (
                Order::Join(2, Spot { of: 1, whole: true, with: None, side: Side::Up, share: 0.25 }),
                r#"{"Join":[2,{"of":1,"whole":true,"side":"Up","share":0.25}]}"#,
            ),
            (Order::Break(1), r#"{"Break":1}"#),
            (Order::Alone(1), r#"{"Alone":1}"#),
            (Order::Exchange(1, 2), r#"{"Exchange":[1,2]}"#),
            (Order::Share(1, 2, 0.25), r#"{"Share":[1,2,0.25]}"#),
            (
                Order::Regrow(3, 1, former),
                r#"{"Regrow":[3,1,{"shape":{"down":0.5,"first":1,"second":2},"folders":{"1":"/a"}}]}"#,
            ),
            (Order::Have { app: "a1".into(), windows: [2, 1].into() }, r#"{"Have":{"app":"a1","windows":[1,2]}}"#),
            (
                Order::Look(Look { beside: 1, has_room: true, path: Some("/a b".into()), line: Some(7) }),
                r#"{"Look":{"beside":1,"has_room":true,"path":"/a b","line":7}}"#,
            ),
            (
                Order::Begin(Beginning { folder: None, like: Some(1), beside: true, name: None }),
                r#"{"Begin":{"folder":null,"like":1,"beside":true}}"#,
            ),
            (
                Order::Begin(Beginning { like: Some(1), name: Some("a".into()), ..Beginning::default() }),
                r#"{"Begin":{"folder":null,"like":1,"beside":false,"name":"a"}}"#,
            ),
            (Order::Come { token: "a1".into(), begins: true }, r#"{"Come":{"token":"a1","begins":true}}"#),
            (Order::Cover(1, true), r#"{"Cover":[1,true]}"#),
            (Order::CoverAgain(1), r#"{"CoverAgain":1}"#),
        ] {
            let line = format!(r#"{{"id":7,"order":{line}}}"#);
            assert_eq!(serde_json::to_string(&Ordered { id: 7, order: order.clone() }).unwrap(), line);
            assert_eq!(serde_json::from_str::<Ordered>(&line).unwrap(), Ordered { id: 7, order });
        }
        let answer = Answer { id: 7, pane: Some(1), wrong: None };
        let line = r#"{"id":7,"pane":1,"wrong":null}"#;
        assert_eq!(serde_json::to_string(&answer).unwrap(), line);
        assert_eq!(serde_json::from_str::<Answer>(line).unwrap(), answer);
    }
}
