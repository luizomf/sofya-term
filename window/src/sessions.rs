//! Creates sessions and panes for the app.

use std::{ffi::OsString, os::unix::net::UnixStream, path::PathBuf};

use rustix::system::uname;
use serde::{Deserialize, Serialize};
use sofya_panes::{List, Pane, Start, current, free_session, name_after};

use crate::{Outcome, tmux};

/// What to run in a new session, where, and with which environment. By default it's the user's shell, with the folder
/// and the environment of this program.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub command: Vec<OsString>,
    pub folder: Option<PathBuf>,
    /// All of its variables. If it's empty, those of this program are used.
    pub environment: Vec<(OsString, OsString)>,
}

impl SpawnRequest {
    /// The pane where it was asked for, by its variables. In a tmux that isn't known, since those are from where the
    /// tmux began.
    pub fn pane(&self) -> Option<u32> {
        let find = |wanted: &str| self.environment.iter().find(|(name, _)| name == wanted).map(|(_, value)| value);
        find("SOFYA_PANE").filter(|_| find("TMUX").is_none())?.to_str()?.strip_prefix('%')?.parse().ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    ByItsUser,
    /// The user typed it.
    As(String),
    /// Any name that is free, for the commands. The tab doesn't show it.
    Automatically,
}

/// Creates a session with a pane that is awake. Its command runs again when it wakes, which is fine, since only its
/// user makes it wake.
///
/// Its server waits for a window for as long as somebody has the connection that comes with it, and a few seconds more.
pub fn begin(list: &List, request: SpawnRequest, named: Named) -> Outcome<(Pane, UnixStream)> {
    let SpawnRequest { command, folder, environment } = request;
    let folder = folder.or_else(|| std::env::current_dir().ok());
    let is_automatic = named == Named::Automatically;
    let wanted = if let Named::As(name) = named { name } else { name_after(folder.as_deref()) };
    let pane = list.add(|panes| {
        let session = free_session(&wanted, panes);
        let automatic = is_automatic.then(|| session.clone());
        let rerun = !command.is_empty();
        let folder = folder.clone();
        Ok::<_, std::io::Error>(Pane { session, automatic, folder, command: command.clone(), rerun, ..Pane::default() })
    })?;
    let environment = (!environment.is_empty()).then_some(environment.as_slice());
    match list.start(&pane, Start { command: &command, environment, ..Start::default() }) {
        Ok(server) => Ok((pane, server)),
        Err(error) => {
            list.kill(pane.number)?; // it may only be slow, and would go on with nobody to find it
            Err(error.into())
        }
    }
}

/// Adds a pane to a session. It sleeps until it's shown.
pub fn add_window(list: &List, session: &str, folder: Option<PathBuf>) -> Outcome<Pane> {
    Ok(list.add(|panes| {
        let size = current(panes, session).and_then(|pane| pane.size);
        Ok::<_, std::io::Error>(Pane { session: session.into(), folder, size, ..Pane::default() })
    })?)
}

/// The folder where the user of a pane is, to begin something else there. If a tmux is in front, that's the folder of
/// the pane that it shows.
pub fn folder_in_sight(list: &List, pane: &Pane) -> Option<PathBuf> {
    let shell = list.process(pane.number).ok().flatten().and_then(|server| sofya_kernel::child(server).ok().flatten());
    let front = shell.and_then(sofya_kernel::foreground).and_then(tmux::folder);
    front.or_else(|| list.folder_of(pane))
}

/// The name of this machine, as in a prompt.
pub fn host() -> String {
    let name = uname().nodename().to_string_lossy().into_owned();
    name.split('.').next().unwrap_or_default().into()
}
