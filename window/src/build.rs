//! Whether the app on the disk is still this one. An app with no window goes on running when a newer build replaces it,
//! and then has to make room for that.

use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};

use crate::Outcome;

pub struct Build {
    program: PathBuf,
    file: File,
}

/// Tells a file from another one in its place, and from itself with other contents.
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

    /// Whether another build is in its place. False if there's no file at all.
    pub fn is_old(&self) -> bool {
        File::at(&self.program).is_ok_and(|file| file != self.file)
    }

    /// Opens the new build, as from the Dock. This one should quit then.
    pub fn open_new(&self) -> Outcome<()> {
        let app = self.program.ancestors().nth(3).ok_or("it isn't in an app")?; // from Contents/MacOS
        let opened = sofya_kernel::output(Command::new("/usr/bin/open").arg("-n").arg(app))?;
        if opened.status.success() {
            return Ok(());
        }
        Err(format!("the new build didn't open: {}", String::from_utf8_lossy(&opened.stderr).trim()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::Folder;

    #[test]
    fn a_build_knows_when_another_took_its_place() {
        let directory = Folder::new();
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
    }
}
