//! A window where an ssh went on to another machine, which has its tab: no list shows it, for as long as whoever goes back to it is there.

use std::{
    io::{BufReader, Write},
    process::{Child, ChildStdin, ChildStdout},
};

use sofya_cli::{Answer, News, hear};

use super::*;

/// The one that listens to an app of another machine.
struct Relay {
    process: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Relay {
    fn new(home: &Home) -> Self {
        let relay = &mut home.command(None, &["relay", "--orders"]);
        let mut process = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (to, from) = (process.stdin.take().unwrap(), BufReader::new(process.stdout.take().unwrap()));
        Self { process, to, from }
    }

    /// Once it's done.
    fn order(&mut self, order: &str) -> Answer {
        writeln!(self.to, r#"{{"id":1,"order":{order}}}"#).unwrap();
        let mut answers =
            std::iter::repeat_with(|| hear::<News>(&mut self.from).unwrap()).flat_map(|news| news.answers);
        let answer = answers.next().unwrap();
        assert_eq!(answer.wrong, None, "{order}");
        answer
    }

    /// As its app does when it quits.
    fn leave(self) {
        let Self { mut process, to, from } = self;
        drop((to, from));
        process.wait().unwrap();
    }
}

/// With nobody to go back to it, it went on where no list shows it, and its user had to know its number to end it.
#[test]
fn it_shows_again_once_the_one_who_covered_it_is_gone_however_that_was() {
    let home = Home::new("covered");
    let mut relay = Relay::new(&home);
    let pane = relay.order(r#"{"Begin":{"folder":null,"like":null,"beside":false}}"#).pane.unwrap();
    let cover = format!(r#"{{"Cover":[{pane},true]}}"#);
    let listed = || home.run(&["lsw", "-aF", "#{pane_id}"]).unwrap_or_default();
    let shown = format!("%{pane}");
    assert_eq!(listed(), shown);
    relay.order(&cover);
    assert_eq!(listed(), "");

    // It hangs, is killed, or its machine restarts: it says nothing.
    relay.process.kill().unwrap();
    // Its number is still there, as it is for good in a container whose first process takes no notice of those that ended.
    home.until("a list with it, as nobody goes back to it", || listed() == shown);
    relay.process.wait().unwrap();
    assert_eq!(listed(), shown);

    // The same app by another way, which may be here before the one of the way before is gone.
    let mut before = Relay::new(&home);
    before.order(&cover);
    let mut relay = Relay::new(&home);
    relay.order(&cover);
    before.leave();
    assert_eq!(listed(), "", "somebody else has it by now");
    relay.leave();
    assert_eq!(listed(), shown);
}
