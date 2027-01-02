//! Typing in a window may have to wait: for somebody who has an unfinished line there, or for the program to read it.
//! It always ends with an answer that says what to do next, since the caller may be an agent with nobody to ask.

use std::{
    io::{self, IsTerminal as _},
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, agents::AGENTS};
use sofya_wire::{Reply, Request, TELL, Typing, Until};

use crate::{Failure, drive::wake, is_from_afar, paint, talk::Talk};

/// After how long to say that it waits for somebody.
const SOON: Duration = Duration::from_millis(500);
/// The same for a program. A shell takes a while to start, and that's no news.
const SLOW: Duration = Duration::from_secs(3);
/// The time to type all of it when no `--timeout` was given: more than a shell takes to start and show its prompt.
const LONGEST: Duration = Duration::from_mins(1);
/// More time than the server was given, for its answer to arrive.
const A_LITTLE: Duration = Duration::from_millis(500);

pub struct Order {
    pub typing: Typing,
    /// Only an agent may get it. A server too old to see to that types it all the same.
    pub for_agent: bool,
    pub then: Option<Until>,
    pub timeout: Option<Duration>,
}

impl Order {
    pub fn give(mut self, list: &List, pane: &Pane) -> Result<Talk, Failure> {
        let began = Instant::now();
        let end = began + self.timeout.map_or(LONGEST, |timeout| timeout + A_LITTLE);
        let whole = self.typing.patience.map(Duration::from_millis);
        // The server only says that it's held when it gives up. So it first gets a moment, and then the rest of the
        // time.
        if let Some(whole) = whole.filter(|whole| tells() && *whole > SOON) {
            self.typing.patience = Some(milliseconds(SOON));
            if let Some(talk) = self.ask(list, pane, end)? {
                return Ok(talk);
            }
            let most = seconds(whole);
            let waits = format!("waiting up to {most} for them. Control C gives up, with nothing typed");
            paint::complain(&format!("somebody has begun a line in %{}, or opened a menu: {waits}", pane.number), None);
            self.typing.patience = Some(milliseconds(whole.saturating_sub(began.elapsed())));
        }
        self.ask(list, pane, end)?.ok_or_else(|| Failure::Held(self.held(pane.number, whole)))
    }

    /// None if somebody had a line there for all that time.
    fn ask(&self, list: &List, pane: &Pane, end: Instant) -> Result<Option<Talk>, Failure> {
        self.ask_over(wake(list, pane)?, pane.number, end)
    }

    /// The same for a window that is awake, over this.
    pub fn ask_over(&self, mut talk: Talk, pane: u32, end: Instant) -> Result<Option<Talk>, Failure> {
        let typing = Box::new(self.typing.clone());
        let is_told = self.for_agent && talk.version >= TELL;
        let mut requests = vec![if is_told { Request::Tell(typing) } else { Request::Type(typing) }];
        requests.extend(self.then.clone().map(Request::Wait));
        talk.ask(&requests)?;
        let patience = Duration::from_millis(self.typing.patience.unwrap_or_default());
        let slow = Instant::now() + patience + SLOW;
        let mut reply = talk.hear(Some(end.min(slow)));
        if slow < end && matches!(reply, Err(Failure::Late)) {
            if tells() {
                paint::complain(&format!("waiting for %{pane} to read all of it. Control C stops the wait"), None);
            }
            reply = talk.hear(Some(end));
        }
        match reply {
            Ok(Some(Reply::Typed(_))) => Ok(Some(talk)),
            Ok(Some(Reply::Held)) => Ok(None),
            Ok(Some(Reply::Failed(why))) => Err(why.into()),
            Ok(Some(_)) => Err("its server answered something else".to_owned().into()),
            Ok(None) => Err("it ended before that was typed".to_owned().into()),
            Err(Failure::Late) => Err(Failure::Unread(self.unread(pane))),
            Err(failure) => Err(failure),
        }
    }

    /// What happened, and then the ways out. That line may belong to somebody asleep, and must be neither lost nor
    /// sent.
    fn held(&self, pane: u32, patience: Option<Duration>) -> String {
        let why = patience.map_or_else(
            || "a line there, and this Enter would send it".into(),
            |patience| format!("a line there, or opened a menu, and after {} it's still so", seconds(patience)),
        );
        let anyway = if self.typing.anyway { "" } else { ", and type --anyway types all the same" };
        let aside = AGENTS.iter().filter_map(|agent| {
            let key = agent.aside?;
            Some(format!(
                "In {}, send-keys -t %{pane} {key} sets a draft aside, and it comes back once your message is sent. ",
                agent.name
            ))
        });
        let aside: String = aside.collect();
        format!(
            "nothing was typed in %{pane}: somebody has begun {why}\n\
             If it isn't yours, leave it as it is, since an Enter would send it. new-window -dP opens a window to work in. \
             {aside}If it's yours, \
             send-keys -t %{pane} C-c lets go of it{anyway}"
        )
    }

    fn unread(&self, pane: u32) -> String {
        format!(
            "%{pane} didn't take all of that in {}: the program there doesn't read what's typed, or hangs\n\
             What it did read is there, and it may read the rest later: look with capture-pane -t %{pane} before you type it again. \
             new-window -dP opens another window, and respawn-window -k -t %{pane} ends what runs in this one and begins again",
            seconds(self.timeout.unwrap_or(LONGEST)),
        )
    }
}

/// Whether a person may read what this says while it waits. Over ssh they may have a terminal there and none here.
fn tells() -> bool {
    io::stderr().is_terminal() || is_from_afar()
}

pub fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// `10 s`, or `0.5 s`.
fn seconds(time: Duration) -> String {
    format!("{} s", (time.as_secs_f64() * 10.0).round() / 10.0)
}
