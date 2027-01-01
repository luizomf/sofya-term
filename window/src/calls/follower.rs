//! Follows the agents in all panes of this machine, with or without a tab: when their user changes the session of a
//! tab, what they left there goes on.

use std::{
    io::{self, Write as _},
    os::unix::net::UnixStream,
    thread,
};

use sofya_cli::{Question, asked};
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
    loop {
        let reply = inbox.take()?;
        if matches!(reply, Some(Reply::Details(_) | Reply::Reported { .. } | Reply::Doing(_))) {
            changes();
        }
        match reply {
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
