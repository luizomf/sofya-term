//! Follows the agents in all panes of this machine, with or without a tab: when their user changes the session of a
//! tab, what they left there goes on.

use std::{
    io::{self, Write as _},
    os::unix::net::UnixStream,
    thread,
};

use sofya_panes::List;
use sofya_wire::{COMMANDS, Details, Doing, Inbox, Notice, Past, Reply, Request, Status, pack};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The details, and whether the program reports, if its server tells.
    Does(Details, Option<bool>),
    /// More about the details that come next. Until another comes, this one stands.
    Doing(Doing),
    /// What came before this app, if its server tells. Comes before the first details.
    Past(Past),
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
