//! What the commands and a relay say of a window whose server hangs.

use std::io::BufReader;

use rustix::process::{Pid, Signal, kill_process};
use sofya_cli::{News, hear};

use super::*;

#[test]
fn a_window_that_hangs_is_awake_for_another_machine_and_says_the_rest_once_it_goes_on() {
    let home = Home::new("hung");
    home.run(&["new", "-d", "-s", "a", "sleep 100"]).unwrap();
    let server = Pid::from_raw(home.list.process(1).unwrap().unwrap().try_into().unwrap()).unwrap();
    // Stopped while this has the list, or it could stop in the middle of a change and block the list too.
    let stop = |_: &mut [Pane]| {
        kill_process(server, Signal::STOP).unwrap();
        thread::sleep(Duration::from_millis(20)); // it stops a little after the signal
    };
    home.list.change(stop).unwrap();
    // Fills the queue of its socket, so that nobody else gets in.
    let end = Instant::now() + PATIENCE;
    while matches!(home.list.knock(1), Ok(Some(_))) && Instant::now() < end {}
    let mut relay =
        sofya_kernel::start(home.command(None, &["relay"]).stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
    let mut lines = BufReader::new(relay.stdout.take().unwrap());
    let hung = hear::<News>(&mut lines);
    kill_process(server, Signal::CONT).unwrap(); // even if a check failed
    let hung = hung.unwrap().windows.remove(0);
    assert!(hung.awake && hung.status.is_none(), "{hung:?}");
    // The relay may find it before the server knows what runs there.
    let runs =
        |news: News| news.windows.iter().any(|window| window.status.as_ref().is_some_and(|it| !it.programs.is_empty()));
    while !runs(hear(&mut lines).unwrap()) {}
    relay.kill().unwrap();
    relay.wait().unwrap();
}
