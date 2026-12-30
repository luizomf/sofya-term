//! What a command types in a window waits for whoever has a line begun there, and for the program to read it. Nobody waits in silence,
//! and nobody forever: the answer always comes, and says what to do next, since whoever reads it may be an agent with nobody to ask.

use std::{
    io::{self, IsTerminal as _},
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane};
use sofya_wire::{Reply, Request, Typing, Until};

use crate::{Failure, drive::wake, is_from_afar, talk::Talk};

/// After how long it says that it waits for somebody.
const SOON: Duration = Duration::from_millis(500);
/// The same for a program. A shell takes a while to start, and that's no news.
const SLOW: Duration = Duration::from_secs(3);
/// For all of it to be typed, when nobody said how long: more than a shell takes to start and to come to its prompt.
const LONGEST: Duration = Duration::from_mins(1);
/// For a server that is about to say that somebody else was typing.
const A_LITTLE: Duration = Duration::from_millis(500);

/// What to type, and what to wait for then.
pub struct Order {
    pub typing: Typing,
    pub then: Option<Until>,
    pub timeout: Option<Duration>,
}

impl Order {
    /// Returns once all of it is typed. What comes next is how the wait went.
    pub fn give(mut self, list: &List, pane: &Pane) -> Result<Talk, Failure> {
        let began = Instant::now();
        let end = began + self.timeout.map_or(LONGEST, |timeout| timeout + A_LITTLE);
        let whole = self.typing.patience.map(Duration::from_millis);
        // The server says that it's held only when it gives up. So it's asked for a moment first, and then for the rest.
        if let Some(whole) = whole.filter(|whole| tells() && *whole > SOON) {
            self.typing.patience = Some(milliseconds(SOON));
            if let Some(talk) = self.ask(list, pane, end)? {
                return Ok(talk);
            }
            let most = seconds(whole);
            eprintln!(
                "sofya: somebody has begun a line in %{}, or opened a menu: waiting up to {most} for them. Control C gives up, with \
                 nothing typed",
                pane.number
            );
            self.typing.patience = Some(milliseconds(whole.saturating_sub(began.elapsed())));
        }
        self.ask(list, pane, end)?.ok_or_else(|| Failure::Held(self.held(pane.number, whole)))
    }

    /// None if somebody was typing there until its patience was over.
    fn ask(&self, list: &List, pane: &Pane, end: Instant) -> Result<Option<Talk>, Failure> {
        let mut talk = wake(list, pane)?;
        let mut requests = vec![Request::Type(Box::new(self.typing.clone()))];
        requests.extend(self.then.clone().map(Request::Wait));
        talk.ask(&requests)?;
        let patience = Duration::from_millis(self.typing.patience.unwrap_or_default());
        let slow = Instant::now() + patience + SLOW;
        let mut reply = talk.hear(Some(end.min(slow)));
        if slow < end && matches!(reply, Err(Failure::Late)) {
            if tells() {
                eprintln!("sofya: waiting for %{} to read all of it. Control C stops the wait", pane.number);
            }
            reply = talk.hear(Some(end));
        }
        match reply {
            Ok(Some(Reply::Typed(_))) => Ok(Some(talk)),
            Ok(Some(Reply::Held)) => Ok(None),
            Ok(Some(Reply::Failed(why))) => Err(why.into()),
            Ok(Some(_)) => Err("its server answered something else".to_owned().into()),
            Ok(None) => Err("it ended before that was typed".to_owned().into()),
            Err(Failure::Late) => Err(Failure::Unread(self.unread(pane.number))),
            Err(failure) => Err(failure),
        }
    }

    /// What happened, and then the ways out: whoever began that line may be asleep, and what they wrote is not to be lost or sent.
    fn held(&self, pane: u32, patience: Option<Duration>) -> String {
        let why = patience.map_or_else(
            || "a line there, and this Enter would send it".into(),
            |patience| format!("a line there, or opened a menu, and after {} it's still so", seconds(patience)),
        );
        let anyway = if self.typing.anyway { "" } else { ", and type --anyway types all the same" };
        format!(
            "nothing was typed in %{pane}: somebody has begun {why}\n\
             If it isn't yours, leave it as it is, since an Enter would send it. new-window -dP opens a window to work in. In Claude Code, \
             send-keys -t %{pane} C-s sets a draft aside, and it comes back once your message is sent. If it's yours, \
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

/// Whether a person may see what it says while it waits. Whoever came by ssh may have no terminal here, and one there.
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
