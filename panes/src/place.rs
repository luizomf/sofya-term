//! Where the files are: in a folder that nobody else can enter.

use std::{
    env,
    ffi::OsStr,
    fs::{self, DirBuilder, Permissions},
    io::{self, ErrorKind},
    os::unix::{
        ffi::OsStrExt as _,
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    sync::LazyLock,
};

use rustix::{fs::Mode, process::umask};

const INSTALLED: &str = "sofya";
/// Another folder, for tests.
const ELSEWHERE: &str = "SOFYA_STATE_DIR";

static DIRECTORY: LazyLock<&str> = LazyLock::new(|| own_program().map_or(INSTALLED, |program| directory(&program)));

/// Whether this is the copy that its user works with, and not a build that somebody tries.
#[must_use]
pub fn is_installed() -> bool {
    *DIRECTORY == INSTALLED
}

/// Whether macOS runs this app from a temporary copy, which has another path each time.
///
/// macOS does that with an app that was downloaded, until somebody moves it with the Finder. The copy isn't in an
/// Applications folder, even if the app itself is.
#[must_use]
pub fn is_a_passing_copy() -> bool {
    own_program().is_ok_and(|program| is_passing(&program))
}

fn is_passing(program: &Path) -> bool {
    cfg!(target_os = "macos") && program.components().any(|part| part.as_os_str() == "AppTranslocation")
}

/// The real path of this program, even if it was started by a link.
///
/// If an update has replaced the file, this is the path of the new one.
///
///  # Errors
///  When there's no such file any more.
pub fn own_program() -> io::Result<PathBuf> {
    unmarked(&env::current_exe()?).canonicalize()
}

/// Linux adds a mark to the path of a file that was deleted, and nothing has that path.
fn unmarked(program: &Path) -> &Path {
    let path = program.as_os_str().as_bytes().strip_suffix(b" (deleted)");
    path.filter(|_| cfg!(target_os = "linux")).map_or(program, |path| Path::new(OsStr::from_bytes(path)))
}

/// Quitting ends all shells. So a build that somebody tries has its own, and can neither end nor show those of the app
/// in use.
fn directory(program: &Path) -> &'static str {
    let is_in = |name: &str| program.ancestors().any(|folder| folder.ends_with(name));
    // A Mac has one place for apps. Linux has many, but a build of Cargo is in none of them.
    let installed = if cfg!(target_os = "macos") { is_in("Applications") } else { !is_in("target") };
    if installed { INSTALLED } else { "sofya-dev" }
}

/// The folder of all of Sofya's files.
pub fn state() -> io::Result<PathBuf> {
    if let Some(elsewhere) = env::var_os(ELSEWHERE).filter(|path| !path.is_empty()) {
        return Ok(elsewhere.into());
    }
    // Neither `$TMPDIR`, which macOS cleans, nor `$XDG_RUNTIME_DIR`, which ends with the login: a server may run for
    // weeks, and what sleeps stays for longer.
    let home = env::home_dir().ok_or_else(|| io::Error::new(ErrorKind::NotFound, "no home directory"))?;
    Ok(home.join(".local/state").join(*DIRECTORY))
}

/// The user who typed the `sudo` that runs this as root. Without a `sudo`, root may well have a home that another user
/// owns, as in a container that got it from outside.
fn sudoer() -> Option<u32> {
    let user = env::var("SUDO_UID").ok()?.parse().ok()?;
    (user != 0 && rustix::process::geteuid().is_root()).then_some(user)
}

/// Whether this folder is, or would be, among the files of this user. With `sudo`, root may keep the home of the user
/// who typed it. They couldn't use what root leaves there, and Sofya would no longer start for them.
fn is_among_those_of(directory: &Path, user: u32) -> bool {
    let nearest = directory.ancestors().find_map(|folder| folder.metadata().ok());
    nearest.is_some_and(|found| found.uid() == user)
}

/// Makes the folder, or fails if others can enter it.
pub fn make_private(directory: &Path) -> io::Result<()> {
    if sudoer().is_some_and(|user| is_among_those_of(directory, user)) {
        let message = format!("{} is yours, and this is root: try it without sudo", directory.display());
        return Err(io::Error::new(ErrorKind::PermissionDenied, message));
    }
    DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    let found = directory.symlink_metadata()?;
    if !found.is_dir() || found.uid() != rustix::process::geteuid().as_raw() || found.mode() & 0o077 != 0 {
        let message = format!("{} must be a directory that's only yours (chmod 700)", directory.display());
        return Err(io::Error::new(ErrorKind::PermissionDenied, message));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// What is known of the pane. While it exists, the pane is in the list.
    pub file: PathBuf,
    /// This one and the next two are its server's.
    pub socket: PathBuf,
    /// Its server holds this while it runs, so that there's never a second one.
    pub lock: PathBuf,
    pub log: PathBuf,
}

impl Place {
    pub(crate) fn inside(directory: &Path, pane: u32) -> Self {
        let file = |suffix| directory.join(format!("{pane}.{suffix}"));
        Self { file: file("json"), socket: file("sock"), lock: file("lock"), log: file("log") }
    }
}

/// Listens on a new socket, and replaces an old one, on which nobody listens any more. Only the user can connect:
/// nobody else can enter the folder or use the socket.
pub fn listen(socket: &Path) -> io::Result<UnixListener> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    // Otherwise a program that starts meanwhile would have a copy of the socket, and still answer there after this one
    // has ended.
    let turn = sofya_kernel::alone();
    let own = umask(Mode::RWXG | Mode::RWXO);
    #[expect(clippy::disallowed_methods, reason = "this is where it's done")]
    let listener = UnixListener::bind(socket);
    umask(own); // the umask for a shell is its user's choice
    drop(turn);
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
        make_private(&directory).unwrap();
        assert_eq!(fs::metadata(&directory).unwrap().mode() & 0o777, 0o700);

        fs::set_permissions(&directory, Permissions::from_mode(0o755)).unwrap();
        assert_eq!(make_private(&directory).unwrap_err().kind(), ErrorKind::PermissionDenied);
        fs::remove_dir(&directory).unwrap();
    }

    #[test]
    fn whose_a_folder_would_be_is_known_before_it_is_there() {
        let home = env::temp_dir().join(format!("sofya-home-{}", process::id()));
        fs::create_dir(&home).unwrap();
        let (state, own) = (home.join(".local/state/sofya"), fs::metadata(&home).unwrap().uid());
        assert!(is_among_those_of(&state, own) && !is_among_those_of(&state, own + 1));
        assert!(is_among_those_of(Path::new("/sofya"), 0), "of root");
        fs::remove_dir(&home).unwrap();
    }

    #[test]
    fn macos_runs_a_copy_of_what_nobody_moved_by_hand() {
        let runs_from = |place: &str| is_passing(&Path::new(place).join("Sofya.app/Contents/MacOS/sofya"));
        assert_eq!(runs_from("/private/var/folders/x1/y2/X/AppTranslocation/0A1B-2C3D/d"), cfg!(target_os = "macos"));
        for stays in [
            "/Applications",
            "/Users/a/Applications",
            "/Users/a/sofya/target",
            "/Volumes/Sofya",
            "/opt/homebrew/Caskroom/a/1",
        ] {
            assert!(!runs_from(stays), "{stays}");
        }
    }

    #[test]
    fn a_socket_is_private_and_takes_the_place_of_a_dead_one() {
        let directory = env::temp_dir().join(format!("sofya-listen-{}", process::id()));
        make_private(&directory).unwrap();
        let socket = Place::inside(&directory, 1).socket;
        for _ in 0..2 {
            let _listener = listen(&socket).unwrap();
            assert_eq!(fs::metadata(&socket).unwrap().mode() & 0o777, 0o600);
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn only_the_installed_app_has_the_shells_of_everyday() {
        for app in ["/Applications", "/somewhere/Applications"] {
            assert_eq!(directory(&Path::new(app).join("Sofya.app/Contents/MacOS/sofya")), "sofya");
        }
        for copy in ["/src/target/Sofya.app/Contents/MacOS/sofya", "/src/target/release/sofya-server"] {
            assert_eq!(directory(Path::new(copy)), "sofya-dev");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_program_is_where_it_was_though_its_file_is_another() {
        for (said, path) in [("/usr/bin/sofya (deleted)", "/usr/bin/sofya"), ("/usr/bin/sofya", "/usr/bin/sofya")] {
            assert_eq!(unmarked(Path::new(said)), Path::new(path));
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn only_what_cargo_built_has_shells_of_its_own() {
        for program in ["/usr/bin/sofya", "/home/me/.local/bin/sofya", "/home/linuxbrew/.linuxbrew/bin/sofya-server"] {
            assert_eq!(directory(Path::new(program)), "sofya", "{program}");
        }
        for copy in ["/src/target/release/sofya", "/src/target/debug/sofya-server"] {
            assert_eq!(directory(Path::new(copy)), "sofya-dev", "{copy}");
        }
    }
}
