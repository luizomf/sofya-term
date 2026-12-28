//! Who a machine is, whatever name or address it's reached by.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read as _},
};

use crate::{List, list::replace};

/// A word that nobody else has, nor could guess.
///
/// # Errors
/// When the system gives none.
pub fn chance() -> io::Result<String> {
    let mut chance = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut chance)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(chance)))
}

impl List {
    /// What tells this machine from any other, for who may have come back to where they are: `localhost`, its name and
    /// its address are one. It's of the list, so another copy of Sofya with a list of its own is another.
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
