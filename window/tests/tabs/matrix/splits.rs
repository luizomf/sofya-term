//! Windows with several shells on another machine, each with a stream of its own in the connection.

use super::*;

/// More than the ten streams that an sshd lets through one connection, if its settings don't say otherwise.
const MANY: u32 = 12;

/// Has these show together there, in columns of four. With none, each is a window of its own again.
fn join(panes: &[u32]) {
    let two = |how: &str, share: f64, first: String, second: String| {
        format!(r#"{{"{how}":{share},"first":{first},"second":{second}}}"#)
    };
    let all = |how: &str, shapes: Vec<String>| {
        let mut shapes = shapes.into_iter().rev();
        let last = shapes.next().unwrap();
        (2..).zip(shapes).fold(last, |rest, (count, shape)| two(how, 1.0 / f64::from(count), shape, rest))
    };
    let column = |panes: &[u32]| all("down", panes.iter().map(ToString::to_string).collect());
    let windows = if panes.is_empty() {
        String::new()
    } else {
        format!(r#"{{"shape":{}}}"#, all("across", panes.chunks(4).map(column).collect()))
    };
    let folder = ".local/state/sofya/panes";
    on("bash", &format!("echo '{{\"windows\":[{windows}]}}' > {folder}/new; mv {folder}/new {folder}/splits"));
}

fn relays() -> usize {
    running("bash", "[s]ofya relay %")
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn more_shells_than_a_connection_has_room_for_show_together_and_come_back_after_a_cut() {
    let (mut app, way) = open("m-many");
    on("bash", "sofya new -d -s many; for one in $(seq 2 12); do sofya new-window -d -t many; done");
    let panes: Vec<_> = (1..=MANY).collect();
    join(&panes);
    let began = Instant::now();
    app.go(false, "bash", "bash");
    until("all of them show", || relays() == panes.len(), || format!("{}\n{}", relays(), app.shows()));
    println!("{MANY} shells there after {:.1?}", began.elapsed());
    let first = app.heard("bash", "echo $SOFYA_PANE $$");
    let columns = |app: &mut App| app.heard("bash", "stty size < /dev/tty | cut -d ' ' -f 2");
    let columns = |app: &mut App| columns(app).parse::<u32>().unwrap();
    let narrow = columns(&mut app);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(relays(), panes.len(), "and they stay");

    way.cut(Cut::Closed);
    until("the machine knows", || relays() == 0, || relays().to_string());
    way.mend();
    let mended = Instant::now();
    until("they all come back", || relays() == panes.len(), || format!("{}\n{}", relays(), app.shows()));
    println!("{MANY} shells back after {:.1?}", mended.elapsed());
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE $$"), first, "with the same keyboard");

    // Meanwhile somebody there takes them apart.
    way.cut(Cut::Closed);
    until("the machine knows", || relays() == 0, || relays().to_string());
    join(&[]);
    way.mend();
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE $$"), first, "the one that had the keyboard");
    assert!(columns(&mut app) > 2 * narrow, "which has all the room");
}
