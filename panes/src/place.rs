//! Where the files are: in a directory nobody else can enter.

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
/// Another directory, for tests.
const ELSEWHERE: &str = "SOFYA_STATE_DIR";

/// For this program.
static DIRECTORY: LazyLock<&str> = LazyLock::new(|| own_program().map_or(INSTALLED, |program| directory(&program)));

/// Whether this is the copy that its user works with, and not one that somebody tries.
#[must_use]
pub fn is_installed() -> bool {
    *DIRECTORY == INSTALLED
}

/// Whether macOS runs a copy of the app, in a folder with another name each time.
///
/// It does that to one that came by a browser, until somebody moves it with the Finder. The copy is in no Applications folder, wherever
/// the app itself is.
#[must_use]
pub fn is_a_passing_copy() -> bool {
    own_program().is_ok_and(|program| is_passing(&program))
}

fn is_passing(program: &Path) -> bool {
    cfg!(target_os = "macos") && program.components().any(|part| part.as_os_str() == "AppTranslocation")
}

/// This program, wherever it really is, whatever link it was started by.
///
/// An update may have put another file in the place of the one that runs. Then it's that one.
///
/// # Errors
/// When there's none there any more.
pub fn own_program() -> io::Result<PathBuf> {
    unmarked(&env::current_exe()?).canonicalize()
}

/// Linux says of a file that is gone where it was, with a mark at the end, and that's the path of nothing.
fn unmarked(program: &Path) -> &Path {
    let path = program.as_os_str().as_bytes().strip_suffix(b" (deleted)");
    path.filter(|_| cfg!(target_os = "linux")).map_or(program, |path| Path::new(OsStr::from_bytes(path)))
}

/// Quitting ends every shell there is, so a copy that somebody tries has shells of its own, and can't
/// end those of the app in use, nor show them.
fn directory(program: &Path) -> &'static str {
    let is_in = |name: &str| program.ancestors().any(|folder| folder.ends_with(name));
    // A Mac has one place for apps. Elsewhere there are many, and what Cargo built is in one that's none of them.
    let installed = if cfg!(target_os = "macos") { is_in("Applications") } else { !is_in("target") };
    if installed { INSTALLED } else { "sofya-dev" }
}

/// Where all that Sofya writes down is.
pub fn state() -> io::Result<PathBuf> {
    if let Some(elsewhere) = env::var_os(ELSEWHERE).filter(|path| !path.is_empty()) {
        return Ok(elsewhere.into());
    }
    // Neither $TMPDIR, which macOS cleans, nor $XDG_RUNTIME_DIR, which ends with the login: a server may
    // stay for weeks, and what sleeps for longer.
    let home = env::home_dir().ok_or_else(|| io::Error::new(ErrorKind::NotFound, "no home directory"))?;
    Ok(home.join(".local/state").join(*DIRECTORY))
}

/// Who typed the `sudo` that this runs by, as root. A root with none may well have a home that another user owns, as in a container
/// that got it from outside.
fn sudoer() -> Option<u32> {
    let user = env::var("SUDO_UID").ok()?.parse().ok()?;
    (user != 0 && rustix::process::geteuid().is_root()).then_some(user)
}

/// Whether this is there, or would be, among the files of this user. A `sudo` may keep the home of who types it, who could do
/// nothing with what root leaves there, nor have a Sofya from then on.
fn is_among_those_of(directory: &Path, user: u32) -> bool {
    let nearest = directory.ancestors().find_map(|folder| folder.metadata().ok());
    nearest.is_some_and(|found| found.uid() == user)
}

/// Makes the directory, or refuses one that others can enter.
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

/// The paths of a pane's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// What's known of the pane. It's in the list for as long as this is there.
    pub file: PathBuf,
    /// Of its server, like the others.
    pub socket: PathBuf,
    /// Held by the server while it lives, so that there's only one.
    pub lock: PathBuf,
    pub log: PathBuf,
}

impl Place {
    pub(crate) fn inside(directory: &Path, pane: u32) -> Self {
        let file = |suffix| directory.join(format!("{pane}.{suffix}"));
        Self { file: file("json"), socket: file("sock"), lock: file("lock"), log: file("log") }
    }
}

/// Listens on a new socket, in place of one that nobody listens to any more. Only the user can connect:
/// nobody else enters the directory, nor may use the socket.
pub fn listen(socket: &Path) -> io::Result<UnixListener> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    // A program that starts meanwhile would have the socket too, and answer there after this one left.
    let turn = sofya_kernel::alone();
    let own = umask(Mode::RWXG | Mode::RWXO);
    #[expect(clippy::disallowed_methods, reason = "this is where it's done")]
    let listener = UnixListener::bind(socket);
    umask(own); // a shell's is the user's business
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
