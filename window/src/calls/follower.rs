//! How each window of this machine is, whether or not it has a tab: its user goes from one session to another in the same
//! tab, and what they left there goes on.

use std::{
    io::{self, Write as _},
    os::unix::net::UnixStream,
    thread,
};

use sofya_panes::List;
use sofya_wire::{COMMANDS, Details, Doing, Inbox, Notice, Past, Reply, Request, Status, pack};

/// What comes of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// And whether its program says how it is, if its server tells that.
    Does(Details, Option<bool>),
    /// More of what the next of those tells, if its server does. What came last stands.
    Doing(Doing),
    /// What came before this app, if its server tells that. It comes before the first of those.
    Past(Past),
    /// Its program rang, or notified, with these words if it gave any. While somebody has it in front of them, that comes
    /// only to the link that shows it.
    Word(String),
}

impl Heard {
    pub fn notice(Notice { title, body }: Notice) -> Self {
        Self::Word(if body.is_empty() { title } else { body })
    }
}

/// Has a thread hear of this one until its server is gone, which is a None. False if nobody is there, or if it's from
/// before anyone could ask. `keep` gets how the shell is, each time that changes, on that thread and before `tell` gets what
/// comes after it.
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
    thread::Builder::new().name("call".into()).spawn(move || {
        if let Err(error) = hear(&mut server, &keep, &tell) {
            eprintln!("%{pane} can't be followed: {error}");
        }
        keep(None);
        tell(None);
    })?;
    Ok(true)
}

fn hear(server: &mut UnixStream, keep: &impl Fn(Option<Status>), tell: &impl Fn(Option<Heard>)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Status(status)) => keep(Some(*status)),
            Some(Reply::Details(details)) => tell(Some(Heard::Does(*details, None))),
            Some(Reply::Reported { details, reports, .. }) => tell(Some(Heard::Does(*details, Some(reports)))),
            Some(Reply::Doing(doing)) => tell(Some(Heard::Doing(doing))),
            Some(Reply::Past(past)) => tell(Some(Heard::Past(past))),
            Some(Reply::Bell) => tell(Some(Heard::Word(String::new()))),
            Some(Reply::Notice(notice)) => tell(Some(Heard::notice(notice))),
            None if !inbox.fill(server)? => return Ok(()),
            Some(_) | None => {}
        }
    }
}
