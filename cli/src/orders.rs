//! What a window on another machine has done to the sessions here. `sofya relay --orders` takes these from its input, a
//! line of JSON each, and answers in its news: it's there already, and a command of its own by ssh would take longer.
//!
//! As with the news, what's here is only added to.

use std::{
    collections::BTreeSet,
    env,
    io::{self, BufRead},
    path::PathBuf,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sofya_panes::{List, Pane, free_session, name_after, text};

use crate::come::receive;

/// Between two looks at a shell that has yet to come to its first prompt.
const AGAIN: Duration = Duration::from_millis(50);
/// How long whoever showed a window may take to leave it, and a shell to come to its first prompt.
const SLOWEST: Duration = Duration::from_secs(10);

/// By the number of a window, whatever its session is called by then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// Nothing: whoever asks wants to know if there's still somebody here.
    Answer,
    /// Somebody is in it now.
    Visit(u32),
    /// An empty name is none.
    NameWindow(u32, String),
    /// Of the session that has it.
    NameSession(u32, String),
    Swap(u32, u32),
    /// To another place of its session: after the last of these.
    MoveAfter(u32, Vec<u32>),
    Sleep(u32),
    End(u32),
    /// The tab that showed it was closed. It ends if nobody would miss it: see `List::close_plain`.
    Close(u32),
    /// The same for one that the tab only had before. One that sleeps stays: its user may want it later.
    LetGo(u32),
    /// All the windows here that have a tab in the app of this machine: see `List::note_tabs`. It comes before what to close.
    Have {
        app: String,
        windows: BTreeSet<u32>,
    },
    /// A new window, which sleeps until somebody shows it. Its number is in the answer.
    Begin(Beginning),
    /// Somebody typed `sofya` in an ssh, and this is the window with it: see `come.rs`. The answer has the window that they want, if
    /// they said which, or a new one if this `begins` one.
    Come {
        token: String,
        begins: bool,
    },
    /// That ssh went from a window of this one, which is out of sight until its user is back, or whoever says so leaves: see
    /// `List::cover`.
    Cover(u32, bool),
}

/// Where something begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beginning {
    /// In this folder, or else where that one is, or where its user logs in.
    #[serde(with = "text::path")]
    pub folder: Option<PathBuf>,
    pub like: Option<u32>,
    /// In the session of that one, and not in another that nobody named.
    pub beside: bool,
}

/// A line of the input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ordered<T = Order> {
    /// Of whoever asks, for the answer.
    pub id: u64,
    pub order: T,
}

/// How that went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub id: u64,
    /// The window that began.
    pub pane: Option<u32>,
    /// None if it's done.
    pub wrong: Option<String>,
}

/// Does what comes in, until nothing more does, and tells how each went. Empty lines are to say that somebody is there.
pub fn obey(list: &List, from: impl BufRead, tell: &(impl Fn(Answer) + Clone + Send + 'static)) -> io::Result<()> {
    let mut endings: Vec<JoinHandle<()>> = vec![];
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
        // One that a later build says is no reason to lose the others.
        let Ok(Ordered { id, order }) = serde_json::from_str::<Ordered<Value>>(&line) else { continue };
        let answer = move |done: io::Result<Option<u32>>| match done {
            Ok(pane) => Answer { id, pane, wrong: None },
            Err(error) => Answer { id, pane: None, wrong: Some(error.to_string()) },
        };
        match serde_json::from_value(order) {
            Err(_) => tell(answer(Err(io::Error::other("the Sofya there is older, and doesn't know how to do that")))),
            // It takes its time, and nobody waits for it.
            Ok(order @ (Order::Close(_) | Order::LetGo(_))) => {
                let (list, tell) = (list.clone(), tell.clone());
                endings.push(thread::spawn(move || tell(answer(follow(&list, order)))));
            }
            Ok(order) => {
                match order {
                    Order::Cover(number, true) => drop(covered.insert(number)),
                    Order::Cover(number, false) => drop(covered.remove(&number)),
                    _ => {}
                }
                tell(answer(follow(list, order)));
            }
        }
    }
    // The last thing that an app says as it leaves is what to close.
    for ending in endings {
        let _ = ending.join(); // one that panicked said so
    }
    // Whoever goes back to these is gone, and nobody else could see them. After a silence it may be here again by another way.
    if ended.is_ok() {
        for number in covered {
            list.cover(number, false)?;
        }
    }
    ended
}

fn follow(list: &List, order: Order) -> io::Result<Option<u32>> {
    match order {
        Order::Answer => {}
        Order::Visit(number) => drop(list.visit(number)?),
        Order::NameWindow(number, name) => drop(list.edit(number, |pane| pane.name = name)?),
        Order::NameSession(number, name) => name_session(list, number, &name)?,
        Order::Swap(one, other) => drop(list.swap(one, other)?),
        Order::MoveAfter(number, left) => drop(list.move_after(number, &left)?),
        Order::Sleep(number) => drop(list.sleep(number)?),
        Order::End(number) => list.kill(number)?,
        Order::Close(number) => close(list, number, true)?,
        Order::LetGo(number) => close(list, number, false)?,
        Order::Have { app, windows } => list.note_tabs(&app, &windows)?,
        Order::Begin(beginning) => return begin(list, &beginning).map(Some),
        Order::Come { token, begins } => return receive(list, &token, begins),
        Order::Cover(number, is_covered) => cover(list, number, is_covered)?,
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

/// Takes one out of sight, or back. It ends with its ssh, as nobody would see what's left.
///
/// # Errors
/// When the list can't be read or changed.
pub fn cover(list: &List, number: u32, is_covered: bool) -> io::Result<()> {
    if list.cover(number, is_covered)? && is_covered {
        let list = list.clone();
        thread::Builder::new().name("covered".into()).spawn(move || {
            if let Err(error) = list.end_after_ssh(number) {
                eprintln!("%{number} stays, though its ssh is over: {error}");
            }
        })?;
    }
    Ok(())
}

/// One that has only begun is busy until its first prompt, and one that no window came to see has no shell at all: its
/// server leaves by itself, and then there's nothing to lose, unless one that sleeps isn't to go. And whoever showed it leaves by
/// a connection of its own, which may be slow. All of that is over as soon as it has a tab again, in any app.
fn close(list: &List, number: u32, asleep_too: bool) -> io::Result<()> {
    let late = Instant::now() + SLOWEST;
    let is_shown = || list.status_within(number, AGAIN).is_some_and(|status| status.shown);
    let (mut had_shell, mut was_new, mut waits) = (!asleep_too, false, true);
    while list.may_end(number)? {
        // One that had a shell and sleeps by now was put to sleep by somebody.
        let is_over = if had_shell { list.end_plain(number)? } else { list.close_plain(number)? };
        let waited = waits;
        had_shell |= list.process(number).and_then(sofya_kernel::child).is_some();
        was_new |= !had_shell || list.is_new(number); // a busy machine takes its time to the first prompt
        waits = Instant::now() < late && (was_new || is_shown());
        // What it waited for may be over since the last try.
        if is_over || !(waits || waited) {
            break;
        }
        thread::sleep(AGAIN);
    }
    Ok(())
}

pub fn begin(list: &List, Beginning { folder, like, beside }: &Beginning) -> io::Result<u32> {
    let panes = list.read()?;
    let like = like.and_then(|like| panes.iter().find(|pane| pane.number == like));
    let folder = folder.clone().or_else(|| like.and_then(|like| list.folder_of(like)));
    let folder = folder.filter(|folder| folder.is_dir()).or_else(env::home_dir);
    let beside = like.filter(|_| *beside).map(|like| like.session.clone());
    let pane = list.add(|panes| {
        let automatic = || free_session(&name_after(folder.as_deref()), panes);
        let automatic = beside.is_none().then(automatic);
        let session = beside.or_else(|| automatic.clone()).unwrap_or_default();
        let pane = Pane { session, automatic, folder: folder.clone(), ..Pane::default() };
        Ok::<_, io::Error>(pane)
    })?;
    Ok(pane.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another build may be at the other side: what's here is only added to.
    #[test]
    fn what_a_line_says_stays_as_it_is() {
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
            (Order::Have { app: "a1".into(), windows: [2, 1].into() }, r#"{"Have":{"app":"a1","windows":[1,2]}}"#),
            (
                Order::Begin(Beginning { folder: None, like: Some(1), beside: true }),
                r#"{"Begin":{"folder":null,"like":1,"beside":true}}"#,
            ),
            (Order::Come { token: "a1".into(), begins: true }, r#"{"Come":{"token":"a1","begins":true}}"#),
            (Order::Cover(1, true), r#"{"Cover":[1,true]}"#),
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
