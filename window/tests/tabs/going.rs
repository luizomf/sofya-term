//! What it costs to go to a window: nothing while somebody else has the list, and it's written down where somebody was.

use std::{
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{far::until, *};

impl App {
    /// The longest that the app kept anyone waiting, in this time.
    fn longest_wait(&mut self, time: Duration) -> Duration {
        let (file, began) = (self.folder.join("composing"), Instant::now());
        let mut longest = Duration::ZERO;
        while began.elapsed() < time {
            let _ = fs::remove_file(&file);
            let asked = Instant::now();
            self.say("composing");
            until("the app answers", || file.exists(), String::new);
            longest = longest.max(asked.elapsed());
        }
        longest
    }
}

/// Whoever has the list is slow on a busy machine, and a user goes on to another window faster than that.
#[test]
fn a_window_that_somebody_went_through_while_the_list_was_taken_was_visited_all_the_same() {
    let mut app = App::open("through");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.open_tab();
    app.until("a tab in front of it", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    let (list, (take, taken), (free, freed)) = (app.list.clone(), mpsc::channel(), mpsc::channel::<()>());
    let holds = thread::spawn(move || {
        list.change(|_| {
            take.send(()).unwrap();
            let _ = freed.recv_timeout(PATIENCE);
        })
    });
    taken.recv().unwrap();
    let began = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
    app.press("18 1", "command");
    app.press("19 2", "command");
    app.longest_wait(Duration::from_millis(1)); // until it did both
    free.send(()).unwrap();
    holds.join().unwrap().unwrap();
    let visited = || {
        let panes = app.list.read().unwrap();
        [1, 2].map(|number| panes.iter().find(|pane| pane.number == number).unwrap().visited)
    };
    until("where they are now", || visited()[1] >= began, || format!("{:?}", visited()));
    let [through, now] = visited();
    assert!(began <= through && through < now, "{through}, and {now}, since {began}");
}
