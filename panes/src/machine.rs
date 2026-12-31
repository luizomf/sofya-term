//! What identifies a machine, by whatever name or address it's reached.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read as _},
};

use crate::{List, list::replace};

/// A random word that nobody else has or could guess.
///
///  # Errors
///  When the system gives no random bytes.
pub fn chance() -> io::Result<String> {
    let mut chance = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut chance)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(chance)))
}

impl List {
    /// A word that only this machine has. So a connection to `localhost`, to its name or to its address can be known to
    /// lead back here. It belongs to the list: another copy of Sofya with its own list has another.
    pub fn machine(&self) -> io::Result<String> {
        let file = self.state().join("machine");
        let read = || match fs::read_to_string(&file) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            said => Ok(said.ok().filter(|said| !said.is_empty())),
        };
        if let Some(machine) = read()? {
            return Ok(machine);
        }
        let _turn = self.lock()?; // or two that ask at once would each make one
        if let Some(machine) = read()? {
            return Ok(machine);
        }
        let machine = chance()?;
        replace(&file, machine.as_bytes())?;
        Ok(machine)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, env, iter, sync::mpsc, thread};

    use super::*;

    #[test]
    fn a_machine_is_the_same_for_all_who_ask_at_once_and_no_other_is() {
        let list =
            |name: &str| List::at(&env::temp_dir().join(format!("sofya-{name}-{}", std::process::id()))).unwrap();
        let [one, other] = ["machine", "another"].map(list);
        let (tell, told) = mpsc::channel();
        thread::scope(|scope| {
            for tell in iter::repeat_n(tell, 8) {
                scope.spawn(|| {
                    let tell = tell;
                    tell.send(one.machine().unwrap()).unwrap();
                });
            }
        });
        let asked: HashSet<_> = told.iter().collect();
        assert_eq!(asked, HashSet::from([one.machine().unwrap()]));
        assert_ne!(one.machine().unwrap(), other.machine().unwrap());
        for list in [one, other] {
            fs::remove_dir_all(list.state()).unwrap();
        }
    }
}
