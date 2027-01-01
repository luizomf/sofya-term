//! The ring of an agent that works turns by itself over the window, wherever it shows.

use super::{
    calls::{let_go, until_logged},
    *,
};

impl App {
    /// Where something turns now, and how far that is from the left and from the top.
    pub(super) fn turning(&mut self) -> Vec<[u32; 2]> {
        let file = self.folder.join("turning");
        let _ = fs::remove_file(&file);
        self.say("turning");
        far::until("it tells", || file.exists(), String::new);
        let places = fs::read_to_string(&file).unwrap();
        let place = |line: &str| line.split(' ').map(|at| at.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap();
        places.lines().map(place).collect()
    }

    pub(super) fn until_turning(&mut self, what: &str, count: usize) -> Vec<[u32; 2]> {
        let end = Instant::now() + PATIENCE;
        loop {
            let rings = self.turning();
            if rings.len() == count {
                return rings;
            }
            assert!(Instant::now() < end, "{what}: {rings:?}");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_ring_turns_on_its_tab_and_in_the_panel_while_the_agent_works() {
    let mut app = App::open("rings");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    let log = app.begin_agent();
    app.open_tab();
    app.until("another tab", &[&first, &format!("{first}-2")], 2);
    app.until_turning("it rests", 0);
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "go gone"]);
    let tab = app.until_turning("it works", 1)[0];
    assert!(tab[1] < 40, "in the row of tabs: {tab:?}");
    app.call_panel();
    let rings = app.until_turning("the panel has it too", 2);
    assert!(rings.contains(&tab) && rings.iter().any(|ring| ring[1] > tab[1]), "{rings:?}");
    app.call_panel();
    assert_eq!(app.until_turning("without the panel", 1), [tab]);
    // The next frame looks at the settings of the system again.
    fs::write(app.folder.join("less-motion"), "").unwrap();
    app.call_panel();
    app.until_turning("they stand still", 0);
    fs::remove_file(app.folder.join("less-motion")).unwrap();
    app.call_panel();
    app.until_turning("not any more", 1);
    let_go(&log, "gone");
    until_logged(&log, "go gone");
    app.until_turning("it's done", 0);
}
