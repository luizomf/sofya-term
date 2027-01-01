//! What this server is, for the report of a bug.

use libghostty_vt::build_info;
use sofya_panes::ServerBuild;
use sofya_wire::{VERSIONS, name_and_version};

pub fn build() -> ServerBuild {
    let library = build_info::version_string().to_string_lossy();
    ServerBuild::new(env!("CARGO_PKG_VERSION"), &library, option_env!("SOFYA_COMMIT").unwrap_or_default())
}

/// What `sofya-server --version --verbose` says. `sofya` reads it.
pub fn verbose() -> String {
    let name = name_and_version("sofya-server", option_env!("SOFYA_COMMIT"));
    format!("{name}libghostty-vt {}\nwire {}-{}\n", build().libghostty, VERSIONS.start(), VERSIONS.end())
}
