//! A window whose ssh went on to another machine is covered: its tab shows that machine, and no list shows the window
//! while somebody may go back to it.

use std::{
    io::{BufReader, Write},
    process::{Child, ChildStdin, ChildStdout},
};

use sofya_cli::{Answer, News, hear};

use super::*;

pub struct Relay {
    process: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Relay {
    pub fn new(home: &Home) -> Self {
        let relay = &mut home.command(None, &["relay", "--orders"]);
        let mut process = sofya_kernel::start(relay.stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
        let (to, from) = (process.stdin.take().unwrap(), BufReader::new(process.stdout.take().unwrap()));
        Self { process, to, from }
    }

    /// Says this, and doesn't wait for the answer.
    pub fn send(&mut self, order: &str) {
        writeln!(self.to, r#"{{"id":2,"order":{order}}}"#).unwrap();
    }

    pub fn order(&mut self, order: &str) -> Answer {
        writeln!(self.to, r#"{{"id":1,"order":{order}}}"#).unwrap();
        let mut answers =
            std::iter::repeat_with(|| hear::<News>(&mut self.from).unwrap()).flat_map(|news| news.answers);
        let answer = answers.find(|answer| answer.id == 1).unwrap();
        assert_eq!(answer.wrong, None, "{order}");
        answer
    }

    fn leave(self) {
        let Self { mut process, to, from } = self;
        drop((to, from));
        process.wait().unwrap();
    }
}

/// Otherwise it would run where nobody can find it.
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

    // The relay is killed or its machine restarts, so it says nothing.
    relay.process.kill().unwrap();
    // The process isn't waited for yet, so its number still exists. In a container whose first process never waits,
    // that's for good.
    home.until("a list with it, as nobody goes back to it", || listed() == shown);
    relay.process.wait().unwrap();
    assert_eq!(listed(), shown);

    // After a cut connection, the new relay may be here before the old one is gone.
    let mut before = Relay::new(&home);
    before.order(&cover);
    let mut relay = Relay::new(&home);
    relay.order(&cover);
    before.leave();
    assert_eq!(listed(), "", "somebody else has it by now");
    relay.leave();
    assert_eq!(listed(), shown);
}
