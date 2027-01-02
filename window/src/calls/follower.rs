//! Follows the agents in all panes of this machine, with or without a tab: when their user changes the session of a
//! tab, what they left there goes on.

use std::{
    io::{self, Write as _},
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_cli::{Question, asked};
use sofya_panes::List;
use sofya_wire::{COMMANDS, Details, Doing, Inbox, Notice, Past, Reply, Request, Status, pack};

/// A moment here, by both clocks of this machine: the first stands still while it sleeps, and somebody may set the
/// second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub steady: Instant,
    pub clock: SystemTime,
}

impl Moment {
    pub fn now() -> Self {
        Self { steady: Instant::now(), clock: SystemTime::now() }
    }

    /// How long after `then` this is, by the clock that says more: the second through a sleep, and the first when
    /// somebody set the other back meanwhile. Set forward, it says too much, and then nothing passes for older than
    /// it is.
    pub fn after(&self, then: &Self) -> Duration {
        let steady = self.steady.saturating_duration_since(then.steady);
        steady.max(self.clock.duration_since(then.clock).unwrap_or_default())
    }
}

/// Since when a pane is as its details say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Since {
    /// By the clock of its machine, in milliseconds since 1970. It only tells one stop from the next, which may be the
    /// same in all the rest: the clock of another machine can't be compared with the one here.
    pub at: u64,
    /// For how long it had been so when its machine said it, by that same clock.
    pub lasted: Duration,
    /// When that was heard here.
    pub heard: Moment,
}

impl Since {
    /// `clock` is what the clock of its machine said when it told this, which was `heard` here.
    pub const fn new(at: u64, clock: u64, heard: Moment) -> Self {
        Self { at, lasted: Duration::from_millis(clock.saturating_sub(at)), heard }
    }

    /// Whether it was already so at that moment here, by more than `margin`. What a machine says takes time to come,
    /// so something may have begun a little before and not count. Another machine goes on while this one sleeps, so
    /// the moments here are compared by both clocks.
    pub fn is_before(&self, then: &Moment, margin: Duration) -> bool {
        self.lasted > self.heard.after(then) + margin
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The details, whether the program reports, and since when it's so, each if whoever says it knows.
    Does(Details, Option<bool>, Option<Since>),
    /// More about the details that come next. Until another comes, this one stands.
    Doing(Doing),
    /// What came before this app, if its server tells. Comes before the first details.
    Past(Past),
    /// The questions of other agents that this one was told of until now. Comes before what it does next.
    Asked(Vec<Question>),
    /// The program rang, or notified with these words. While somebody has the pane in front of them, only the link that
    /// shows it gets this.
    Word(String),
}

impl Heard {
    pub fn notice(Notice { title, body }: Notice) -> Self {
        Self::Word(if body.is_empty() { title } else { body })
    }
}

/// Starts a thread that follows this pane until its server is gone, and then says None. False if there's no server, or
/// it's too old. Each time the status of the shell changes, `keep` gets it on that thread, before `tell` gets what
/// comes after.
pub fn follow(
    list: &List,
    pane: u32,
    keep: impl Fn(Option<Status>) + Send + 'static,
    tell: impl Fn(Option<Heard>) + Send + 'static,
) -> io::Result<bool> {
    let Some(version) = list.version(pane)?.filter(|version| *version >= COMMANDS) else { return Ok(false) };
    let Some(mut server) = list.knock(pane)? else { return Ok(false) };
    let mut hello = vec![];
    pack(&Request::Hello(version), &mut hello)?;
    pack(&Request::Watch, &mut hello)?;
    pack(&Request::Follow, &mut hello)?;
    server.write_all(&hello)?;
    let list = list.clone();
    thread::Builder::new().name("call".into()).spawn(move || {
        let changes = || tell(Some(Heard::Asked(asked(&list, pane))));
        if let Err(error) = hear(&mut server, &keep, &changes, &tell) {
            eprintln!("%{pane} can't be followed: {error}");
        }
        keep(None);
        tell(None);
    })?;
    Ok(true)
}

/// `changes` is called before it tells that what goes on there is another thing now.
fn hear(
    server: &mut UnixStream,
    keep: &impl Fn(Option<Status>),
    changes: &impl Fn(),
    tell: &impl Fn(Option<Heard>),
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    // A server says since when right before the details that it's of, and both are of one moment.
    let mut at = None;
    let since = |at: Option<u64>| {
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis().try_into().ok()?;
        Some(Since::new(at?, clock, Moment::now()))
    };
    loop {
        let reply = inbox.take()?;
        if matches!(reply, Some(Reply::Details(_) | Reply::Reported { .. } | Reply::Doing(_))) {
            changes();
        }
        match reply {
            Some(Reply::Status(status)) => keep(Some(*status)),
            Some(Reply::Details(details)) => tell(Some(Heard::Does(*details, None, since(at)))),
            Some(Reply::Reported { details, reports, .. }) => {
                tell(Some(Heard::Does(*details, Some(reports), since(at))));
            }
            Some(Reply::Doing(doing)) => {
                at = Some(doing.since);
                tell(Some(Heard::Doing(doing)));
            }
            Some(Reply::Past(past)) => tell(Some(Heard::Past(past))),
            Some(Reply::Bell) => tell(Some(Heard::Word(String::new()))),
            Some(Reply::Notice(notice)) => tell(Some(Heard::notice(notice))),
            None if !inbox.fill(server)? => return Ok(()),
            Some(_) | None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use sofya_wire::{Activity, Stop};

    use super::*;

    /// The rules tell two stops apart by this time, and know by it whether one is older than an Enter.
    #[test]
    fn how_a_pane_is_comes_with_the_time_that_its_server_said_before_it() {
        let (mut here, mut server) = sofya_kernel::pair().unwrap();
        let details = Details { at_prompt: Some(false), activity: Activity::Stopped(Stop::Done(String::new())) };
        let reported = Reply::Reported { details: Box::new(details.clone()), reports: true, printed: 0 };
        let clock: u64 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis().try_into().unwrap();
        let mut said = vec![];
        for reply in [
            reported.clone(),
            Reply::Doing(Doing { words: String::new(), since: clock - 5000 }),
            reported,
            Reply::Details(Box::new(details)),
        ] {
            pack(&reply, &mut said).unwrap();
        }
        server.write_all(&said).unwrap();
        drop(server);
        let heard = RefCell::new(vec![]);
        hear(&mut here, &|_| (), &|| (), &|news| heard.borrow_mut().extend(news)).unwrap();
        let heard = heard.into_inner();
        let times = heard.iter().filter_map(|news| match news {
            Heard::Does(_, _, since) => Some(since.map(|since| (since.at, since.lasted.as_secs()))),
            _ => None,
        });
        let told = Some((clock - 5000, 5));
        assert_eq!(times.collect::<Vec<_>>(), [None, told, told], "none from a server that said no time yet");
    }
}
