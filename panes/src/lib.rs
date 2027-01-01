//! The panes that Sofya keeps. Each has a shell and a server. A pane whose server is gone is asleep, and wakes with a
//! new shell in the same folder.
//!
//! No program is in charge of them. The list is a folder with a small file for each pane. The window, the servers and
//! the command line all change it, one at a time.

// The server changes the list too, and a panic there takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

pub mod agents;
pub mod back;
mod build;
mod conversation;
mod covered;
pub mod files;
mod list;
#[cfg(target_os = "macos")]
mod login;
mod machine;
mod names;
mod place;
mod plain;
#[cfg(target_os = "linux")]
mod scope;
mod servers;
pub mod shells;
pub mod ssh;
mod tabs;
mod target;
pub mod text;

pub use build::ServerBuild;
pub use conversation::{Conversation, Running};
pub use covered::Holder;
pub use list::{Damage, List, Pane, current, entry, index, last, replace, session, sessions, shell};
pub use machine::chance;
pub use names::{check_session, free_session, name_after, readable};
pub use place::{Place, is_a_passing_copy, is_installed, listen, make_private, own_program, state};
pub use plain::{SHELLS, gives_way, is_plain};

/// What the shell of the account gets before the command line of a new window. `shells` knows it for a script.
pub const FOR_A_LINE: &str = "-lic";
pub use servers::{Start, is_spent};
pub use target::{address, find, find_beside, find_from, only_session};
