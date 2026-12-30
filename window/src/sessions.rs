//! Begins sessions and windows, for the app.

use std::{ffi::OsString, path::PathBuf};

use rustix::system::uname;
use serde::{Deserialize, Serialize};
use sofya_panes::{List, Pane, Start, current, free_session, name_after};

use crate::{Outcome, tmux};

/// A request to start a session: the command, where, and its environment. By default the user's shell, where
/// and as this program is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub command: Vec<OsString>,
    pub folder: Option<PathBuf>,
    /// All its variables, or none for those of this program.
    pub environment: Vec<(OsString, OsString)>,
}

impl SpawnRequest {
    /// The window where it was asked for, by its variables. In a tmux nobody knows: that has those of where it began.
    pub fn pane(&self) -> Option<u32> {
        let find = |wanted: &str| self.environment.iter().find(|(name, _)| name == wanted).map(|(_, value)| value);
        find("SOFYA_PANE").filter(|_| find("TMUX").is_none())?.to_str()?.strip_prefix('%')?.parse().ok()
    }
}

/// Whether whoever begins a session has said what it's about, by picking it among others by its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    ByItsUser,
    /// They typed it.
    As(String),
    /// It has to be called something for the commands, and its tab says nothing of it.
    Automatically,
}

/// A new session, with one window that is awake. Its command runs again when it wakes: whoever typed it is the
/// one who goes there.
pub fn begin(list: &List, request: SpawnRequest, named: Named) -> Outcome<Pane> {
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
    if let Err(error) = list.start(&pane, Start { command: &command, environment, ..Start::default() }) {
        list.kill(pane.number)?; // it may only be slow, and would go on where nobody finds it
        return Err(error.into());
    }
    Ok(pane)
}

/// Another window for a session, asleep until it's shown.
pub fn add_window(list: &List, session: &str, folder: Option<PathBuf>) -> Outcome<Pane> {
    Ok(list.add(|panes| {
        let size = current(panes, session).and_then(|pane| pane.size);
        Ok::<_, std::io::Error>(Pane { session: session.into(), folder, size, ..Pane::default() })
    })?)
}

/// Where the user of a pane is, to begin something else there: with a tmux in front, in the pane that it shows.
pub fn folder_in_sight(list: &List, pane: &Pane) -> Option<PathBuf> {
    let shell = list.process(pane.number).ok().flatten().and_then(|server| sofya_kernel::child(server).ok().flatten());
    let front = shell.and_then(sofya_kernel::foreground).and_then(tmux::folder);
    front.or_else(|| list.folder_of(pane))
}

/// The name of this Mac, as in a prompt.
pub fn host() -> String {
    let name = uname().nodename().to_string_lossy().into_owned();
    name.split('.').next().unwrap_or_default().into()
}
