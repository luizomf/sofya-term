//! Where the socket is: in a directory nobody else can enter.

use std::{
    env,
    fs::{self, DirBuilder, Permissions},
    io::{self, ErrorKind},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    sync::LazyLock,
};

use rustix::{fs::Mode, process::umask};

const INSTALLED: &str = "sofya";

/// For this program, wherever it really is, whatever link it was started by.
static DIRECTORY: LazyLock<&str> = LazyLock::new(|| {
    let program = env::current_exe().and_then(|program| program.canonicalize());
    program.map_or(INSTALLED, |program| directory(&program))
});

/// Quitting ends every session there is, so a copy that somebody tries has sessions of its own,
/// and can't end those of the app in use, nor show them.
fn directory(program: &Path) -> &'static str {
    let installed = program.ancestors().any(|folder| folder.ends_with("Applications"));
    if installed || !cfg!(target_os = "macos") { INSTALLED } else { "sofya-dev" }
}

/// The paths of a session's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub socket: PathBuf,
    /// Held by the server while it lives, so that there's only one.
    pub lock: PathBuf,
    pub log: PathBuf,
    /// What the window says of the tab, for the next one. It lasts as long as the shell may come back.
    pub tab: PathBuf,
}

impl Place {
    /// `name` tells sessions apart. Makes the directory, or refuses one that others can enter.
    pub fn new(name: &str) -> io::Result<Self> {
        let runtime = env::var_os("XDG_RUNTIME_DIR").filter(|path| !path.is_empty()).map(PathBuf::from);
        // Not $TMPDIR: macOS cleans it, and the server may stay for weeks.
        let base = runtime.or_else(|| Some(env::home_dir()?.join(".local/state")));
        let base = base.ok_or_else(|| io::Error::new(ErrorKind::NotFound, "no home directory"))?;
        Self::inside(&base.join(*DIRECTORY), name)
    }

    /// The files of the session with this name, in this directory, which `new` picks by itself.
    pub fn inside(directory: &Path, name: &str) -> io::Result<Self> {
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || "-_".contains(c)) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "a session's name has letters, digits, - and _"));
        }
        DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
        let found = directory.symlink_metadata()?;
        if !found.is_dir() || found.uid() != rustix::process::geteuid().as_raw() || found.mode() & 0o077 != 0 {
            let message = format!("{} must be a directory that's only yours (chmod 700)", directory.display());
            return Err(io::Error::new(ErrorKind::PermissionDenied, message));
        }
        let file = |suffix| directory.join(format!("{name}.{suffix}"));
        Ok(Self { socket: file("sock"), lock: file("lock"), log: file("log"), tab: file("tab") })
    }
}

/// Listens on a new socket, in place of one that nobody listens to any more. Only the user can connect: nobody
/// else enters the directory, nor may use the socket.
pub fn listen(socket: &Path) -> io::Result<UnixListener> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let own = umask(Mode::RWXG | Mode::RWXO);
    let listener = UnixListener::bind(socket);
    umask(own); // a shell's is the user's business
    let listener = listener?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    #[test]
    fn the_directory_is_private_or_refused() {
        let directory = env::temp_dir().join(format!("sofya-place-{}", process::id()));
        Place::inside(&directory, "main").unwrap();
        assert_eq!(fs::metadata(&directory).unwrap().mode() & 0o777, 0o700);

        fs::set_permissions(&directory, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(Place::inside(&directory, "main").unwrap_err().kind(), ErrorKind::PermissionDenied);
        fs::remove_dir(&directory).unwrap();
    }

    #[test]
    fn a_socket_is_private_and_takes_the_place_of_a_dead_one() {
        let directory = env::temp_dir().join(format!("sofya-listen-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        for _ in 0..2 {
            let _listener = listen(&place.socket).unwrap();
            assert_eq!(fs::metadata(&place.socket).unwrap().mode() & 0o777, 0o600);
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn only_the_installed_app_has_the_sessions_of_everyday() {
        for app in ["/Applications", "/somewhere/Applications"] {
            assert_eq!(directory(&Path::new(app).join("Sofya.app/Contents/MacOS/sofya")), "sofya");
        }
        for copy in ["/src/target/Sofya.app/Contents/MacOS/sofya", "/src/target/release/sofya-server"] {
            assert_eq!(directory(Path::new(copy)), "sofya-dev");
        }
    }

    #[test]
    fn a_name_cannot_leave_the_directory() {
        for name in ["", "../x", "a/b", "."] {
            assert_eq!(Place::inside(Path::new("/nowhere"), name).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
    }
}
