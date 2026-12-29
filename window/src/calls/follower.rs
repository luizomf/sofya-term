//! How each window of this machine is, whether or not it has a tab: its user goes from one session to another in the same
//! tab, and what they left there goes on.

use std::{
    io::{self, Write as _},
    os::unix::net::UnixStream,
    thread,
};

use sofya_panes::List;
use sofya_wire::{COMMANDS, Details, Inbox, Reply, Request, pack};

/// Has a thread hear of this one until its server is gone, which is a None. False if nobody is there, or if it's from
/// before anyone could ask.
pub fn follow(list: &List, pane: u32, tell: impl Fn(Option<Details>) + Send + 'static) -> io::Result<bool> {
    let Some(version) = list.version(pane).filter(|version| *version >= COMMANDS) else { return Ok(false) };
    let Some(mut server) = list.knock(pane)? else { return Ok(false) };
    let mut hello = vec![];
    pack(&Request::Hello(version), &mut hello)?;
    pack(&Request::Follow, &mut hello)?;
    server.write_all(&hello)?;
    thread::Builder::new().name("call".into()).spawn(move || {
        if let Err(error) = hear(&mut server, &tell) {
            eprintln!("%{pane} can't be followed: {error}");
        }
        tell(None);
    })?;
    Ok(true)
}

fn hear(server: &mut UnixStream, tell: &impl Fn(Option<Details>)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Details(details)) => tell(Some(*details)),
            None if !inbox.fill(server)? => return Ok(()),
            Some(_) | None => {}
        }
    }
}
