//! Which build of the app this is. An app that stays with no window is still there when a new build
//! takes its place on the disk, and has to give way to it.

use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};

use crate::Outcome;

pub struct Build {
    program: PathBuf,
    /// The file that this one was started from.
    file: File,
}

/// It tells a file from another one put in its place, and from itself with something else in it.
#[derive(PartialEq, Eq)]
struct File {
    disk: u64,
    number: u64,
    written: (i64, i64),
}

impl File {
    fn at(path: &Path) -> io::Result<Self> {
        let found = fs::metadata(path)?;
        Ok(Self { disk: found.dev(), number: found.ino(), written: (found.mtime(), found.mtime_nsec()) })
    }
}

impl Build {
    pub fn this() -> io::Result<Self> {
        Self::of(env::current_exe()?)
    }

    fn of(program: PathBuf) -> io::Result<Self> {
        let file = File::at(&program)?;
        Ok(Self { program, file })
    }

    /// Whether there's another one in its place. While there's none it's still this one.
    pub fn is_old(&self) -> bool {
        File::at(&self.program).is_ok_and(|file| file != self.file)
    }

    /// Opens the one in its place, as from the Dock. It's for this one to leave then.
    pub fn open_new(&self) -> Outcome<()> {
        let app = self.program.ancestors().nth(3).ok_or("it isn't in an app")?; // from Contents/MacOS
        let opened = Command::new("/usr/bin/open").arg("-n").arg(app).output()?;
        if opened.status.success() {
            return Ok(());
        }
        Err(format!("the new build didn't open: {}", String::from_utf8_lossy(&opened.stderr).trim()).into())
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    #[test]
    fn a_build_knows_when_another_took_its_place() {
        let directory = env::temp_dir().join(format!("sofya-build-{}", process::id()));
        let app = |name: &str| directory.join(name).join("Contents/MacOS/sofya");
        for name in ["Sofya.app", "new/Sofya.app"] {
            fs::create_dir_all(app(name).parent().unwrap()).unwrap();
            fs::write(app(name), "the same size").unwrap();
        }
        let build = Build::of(app("Sofya.app")).unwrap();
        assert!(!build.is_old());
        fs::rename(directory.join("Sofya.app"), directory.join("old")).unwrap();
        assert!(!build.is_old(), "nothing to give way to");
        fs::rename(directory.join("new/Sofya.app"), directory.join("Sofya.app")).unwrap();
        assert!(build.is_old());
        let new = Build::of(app("Sofya.app")).unwrap();
        assert!(!new.is_old(), "it doesn't give way in turn");
        fs::remove_dir_all(&directory).unwrap();
    }
}
