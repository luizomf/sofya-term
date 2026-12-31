//! A program that was killed and left something running, as an editor leaves its helpers. The server checks whether
//! that has ended at each key and each output, for as long as it runs.

use super::*;

const EDITOR: &str =
    r#"printf "\033[?1004h\033[>1u\r\nediting"; sleep 60 & dd bs=1 count=1 2>/dev/null >&2; kill -9 $$"#;

fn reads(process: u32) -> u64 {
    let said = fs::read_to_string(format!("/proc/{process}/io")).unwrap();
    said.lines().find_map(|line| line.strip_prefix("syscr: ")).unwrap().parse().unwrap()
}

struct Others(Vec<Child>);

impl Others {
    fn start(count: usize) -> Self {
        Self((0..count).map(|_| Command::new("sleep").arg("60").spawn().unwrap()).collect())
    }
}

impl Drop for Others {
    fn drop(&mut self) {
        for other in &mut self.0 {
            let _ = other.kill();
            let _ = other.wait();
        }
    }
}

/// Reading all the processes of the machine at each key would show here. It still happens now and then, for the names
/// of the programs in front, which hardly counts among so many keys.
#[test]
fn a_key_costs_little_after_a_program_that_was_killed_and_left_a_child() {
    const KEYS: u64 = 500;
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; sh -c "$EDITOR"; printf '\r\n~prompt '; cat"#;
    let server = Server::start_as("left", &sh(script), |server| {
        server.env("EDITOR", EDITOR);
    });
    let mut window = server.window();
    window.see("editing");
    window.type_in("q");
    window.see("prompt");
    let _others = Others::start(200);
    let before = reads(server.process.id());
    (0..KEYS).for_each(|_| window.type_in("."));
    window.type_in("\r\nover");
    window.see("over");
    let each = (reads(server.process.id()) - before) / KEYS;
    assert!(each < 50, "{each} reads for each key");
}
