//! What a window on another machine has done to the sessions here. `sofya relay --orders` takes these from its input, a
//! line of JSON each, and answers in its news: it's there already, and a command of its own by ssh would take longer.
//!
//! As with the news, what's here is only added to.

use std::{
    env,
    io::{self, BufRead},
    path::PathBuf,
    thread::{self, JoinHandle},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sofya_panes::{List, Pane, free_session, name_after, text};

/// Between two looks at a shell that has yet to come to its first prompt.
const AGAIN: Duration = Duration::from_millis(50);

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
    /// A new window, which sleeps until somebody shows it. Its number is in the answer.
    Begin(Beginning),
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
            Ok(Order::Close(number)) => {
                let (list, tell) = (list.clone(), tell.clone());
                endings.push(thread::spawn(move || tell(answer(close(&list, number).map(|()| None)))));
            }
            Ok(order) => tell(answer(follow(list, order))),
        }
    }
    // The last thing that an app says as it leaves is what to close.
    for ending in endings {
        let _ = ending.join(); // one that panicked said so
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
        Order::Close(number) => close(list, number)?,
        Order::Begin(beginning) => return begin(list, &beginning).map(Some),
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

/// One that has only begun is busy until its first prompt.
fn close(list: &List, number: u32) -> io::Result<()> {
    let mut is_over = list.close_plain(number)?;
    while !is_over && list.is_new(number) {
        thread::sleep(AGAIN);
        is_over = list.end_plain(number)?;
    }
    Ok(())
}

fn begin(list: &List, Beginning { folder, like, beside }: &Beginning) -> io::Result<u32> {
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
            (
                Order::Begin(Beginning { folder: None, like: Some(1), beside: true }),
                r#"{"Begin":{"folder":null,"like":1,"beside":true}}"#,
            ),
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
