//! How many files the server and its shell may open, and what the server does with none left.

use std::io::Read as _;

use rustix::process::{Resource, getrlimit};

use super::*;

/// The server and the app ask for more, and some programs misbehave with many.
#[test]
fn a_shell_may_open_as_many_files_as_with_no_sofya_around_it() {
    let own = getrlimit(Resource::Nofile);
    let say = |limit: Option<u64>| limit.map_or_else(|| "unlimited".into(), |limit| limit.to_string());
    let command = ["/bin/sh", "-c", r#"echo "$(ulimit -Sn) $(ulimit -Hn), $(env | grep -c SOFYA_FILES)"; cat"#];
    let expected = |soft| format!("{} {}, 0", say(soft), say(own.maximum));
    let server = Server::start_as("files", &command, |server| _ = server.env_remove("SOFYA_FILES"));
    server.window().see(&expected(own.current));
    let told = Server::start_as("files-told", &command, |server| _ = server.env("SOFYA_FILES", "123"));
    told.window().see(&expected(Some(123)));
}

/// The processor time that it has used, in seconds.
fn worked(process: u32) -> f64 {
    let said = Command::new("ps").args(["-o", "time=", "-p", &process.to_string()]).output().unwrap();
    let said = String::from_utf8(said.stdout).unwrap();
    said.trim().split([':', '-']).fold(0.0, |all, part| f64::mul_add(all, 60.0, part.parse().unwrap()))
}

#[test]
fn a_server_with_no_files_left_goes_on_with_whoever_it_has_and_rests() {
    let limited = |server: &mut Command| {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", r#"ulimit -n 24; exec "$@""#, "sh"]).arg(server.get_program()).args(server.get_args());
        for (name, value) in server.get_envs() {
            value.map(|value| shell.env(name, value));
        }
        shell.stdin(Stdio::null());
        *server = shell;
    };
    let server = Server::start_as("no-files", &["/bin/cat"], limited);
    let mut window = server.window();
    window.type_in("before\r");
    window.see("before");
    let others: Vec<_> = (0..40).map(|_| server.knock()).collect();
    let before = worked(server.process.id());
    thread::sleep(Duration::from_secs(2));
    let work = worked(server.process.id()) - before;
    assert!(work < 1.0, "it looked for who can't come in all the time: {work}");
    window.type_in("meanwhile\r");
    window.see("meanwhile");

    // On a Mac, each try to let one in with no files would have ended the connection of one that waits.
    let has_ended = |mut other: &UnixStream| {
        other.set_nonblocking(true).is_err() || other.read(&mut [0]).is_ok_and(|read| read == 0)
    };
    assert_eq!(others.iter().filter(|other| has_ended(other)).count(), 0, "whoever can't come in yet waits for it");

    drop(others);
    let mut late = server.window();
    late.see("meanwhile");
    late.type_in("after\r");
    late.see("after");
}
