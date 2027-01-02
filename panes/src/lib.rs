//! The panes that Sofya keeps. Each has a shell and a server. A pane whose server is gone is asleep, and wakes with a
//! new shell in the same folder.
//!
//! No program is in charge of them. The list is a folder with a small file for each pane. The window, the servers and
//! the command line all change it, one at a time.

// The server changes the list too, and a panic there takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

pub mod address;
pub mod agents;
pub mod back;
mod build;
mod closing;
mod conversation;
mod covered;
pub mod files;
mod list;
#[cfg(target_os = "macos")]
mod login;
mod machine;
mod moves;
mod names;
mod place;
mod plain;
#[cfg(target_os = "linux")]
mod scope;
mod servers;
pub mod shells;
mod splits;
pub mod ssh;
mod tabs;
mod target;
pub mod text;
mod windows;

pub use build::ServerBuild;
pub use closing::{Closing, Closings};
pub use conversation::{Conversation, Running};
pub use covered::Holder;
pub use list::{Damage, List, Pane, current, last, replace, session, shell, without_damaged};
pub use machine::chance;
pub use names::{check_session, free_session, name_after, readable};
pub use place::{Place, is_a_passing_copy, is_installed, listen, make_private, own_program, state};
pub use plain::{SHELLS, gives_way};

/// What the shell of the account gets before the command line of a new window. `shells` knows it for a script.
pub const FOR_A_LINE: &str = "-lic";
pub use servers::{Start, is_spent};
pub use splits::{Former, Line, Shape, Side, Splits, Spot, Two};
pub use target::{Found, only_session};
pub use windows::{Window, Windows};
