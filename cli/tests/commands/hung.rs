//! What others hear of a window whose server hangs.

use std::io::BufReader;

use rustix::process::{Pid, Signal, kill_process};
use sofya_cli::{News, hear};

use super::*;

#[test]
fn a_window_that_hangs_is_awake_for_another_machine_and_says_the_rest_once_it_goes_on() {
    let home = Home::new("hung");
    home.run(&["new", "-d", "-s", "a", "sleep 100"]).unwrap();
    let server = Pid::from_raw(home.list.process(1).unwrap().unwrap().try_into().unwrap()).unwrap();
    // Not while it changes the list, or that would wait for it too.
    let stop = |_: &mut [Pane]| {
        kill_process(server, Signal::STOP).unwrap();
        thread::sleep(Duration::from_millis(20)); // it may be running, and hears of it a little later
    };
    home.list.change(stop).unwrap();
    // As many as the system keeps for it.
    let end = Instant::now() + PATIENCE;
    while matches!(home.list.knock(1), Ok(Some(_))) && Instant::now() < end {}
    let mut relay =
        sofya_kernel::start(home.command(None, &["relay"]).stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
    let mut lines = BufReader::new(relay.stdout.take().unwrap());
    let hung = hear::<News>(&mut lines);
    kill_process(server, Signal::CONT).unwrap(); // whatever comes of the rest
    let hung = hung.unwrap().windows.remove(0);
    assert!(hung.awake && hung.status.is_none(), "{hung:?}");
    // It may be found before it knows what runs there.
    let runs =
        |news: News| news.windows.iter().any(|window| window.status.as_ref().is_some_and(|it| !it.programs.is_empty()));
    while !runs(hear(&mut lines).unwrap()) {}
    relay.kill().unwrap();
    relay.wait().unwrap();
}
