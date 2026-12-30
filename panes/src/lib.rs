//! The panes that Sofya keeps. Each is a shell with its server, or was one: a pane whose server isn't
//! there is asleep, and wakes with a new shell in the same folder.
//!
//! There's no program in charge of them. The list is a folder with a small file for each pane, which the
//! window, the servers and the command line all change, one at a time.

// The server changes the list too, and a panic there takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

pub mod back;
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
mod tabs;
mod target;
pub mod text;

pub use conversation::{Agent, Conversation};
pub use covered::Holder;
pub use list::{Damage, List, Pane, current, entry, index, last, replace, session, sessions, shell};
pub use machine::chance;
pub use names::{check_session, free_session, name_after, readable};
pub use place::{Place, is_a_passing_copy, is_installed, listen, make_private, own_program, state};
pub use plain::{SHELLS, gives_way, is_plain};
pub use servers::{Start, is_spent};
pub use target::{address, find, find_beside, find_from, only_session};
