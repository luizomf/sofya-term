//! Reading the list when the program can open no more files, or only a few. This test has a file of its own, since the
//! tests of a file share a process.

use std::{env, fs::File, io, process};

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use sofya_panes::{List, Pane, Side, Spot, listen};

const MOST: u64 = 64;

/// Opens all files that the limit allows, except for this many.
fn hoard(room: usize) -> Vec<File> {
    let mut files: Vec<_> = std::iter::from_fn(|| File::open("/dev/null").ok()).collect();
    files.truncate(files.len() - room);
    files
}

#[test]
fn whoever_has_no_files_left_never_hears_that_a_window_is_gone_or_asleep() {
    let list = List::at(&env::temp_dir().join(format!("sofya-exhausted-{}", process::id()))).unwrap();
    let automatic = |name: &str| Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
    let panes = ["a", "b", "c"].map(|name| list.add(|_| Ok::<_, io::Error>(automatic(name))).unwrap().number);
    let [awake, asleep, _] = panes;
    let spot = Spot { of: panes[2], whole: false, with: None, side: Side::Right, share: 0.5 };
    let split = list.split(spot, |_| Pane::default()).unwrap().unwrap().number;
    let panes = [panes[0], panes[1], panes[2], split];
    // This process claims to be its server. It answers nobody, so the shell must never be taken for one that only
    // waits.
    let place = list.place(awake);
    std::fs::write(&place.lock, format!("{} 1 1", process::id())).unwrap();
    let _listener = listen(&place.socket).unwrap();
    let of = |list: io::Result<Vec<Pane>>| list.map(|all| all.iter().map(|pane| pane.number).collect::<Vec<_>>());

    setrlimit(Resource::Nofile, Rlimit { current: Some(MOST), ..getrlimit(Resource::Nofile) }).unwrap();
    let mut failed = 0;
    for room in 0..8 {
        let hoarded = hoard(room);
        for read in [of(list.read_all()), of(list.read())] {
            failed += usize::from(read.is_err());
            assert!(read.as_ref().map_or(true, |read| *read == panes), "with room for {room}: {read:?}");
        }
        let splits = list.read_windows().map(|(_, splits)| splits.shapes().count());
        failed += usize::from(splits.is_err());
        assert!(splits.as_ref().map_or(true, |splits| *splits == 1), "with room for {room}: {splits:?}");
        assert!(panes.iter().all(|pane| !list.is_gone(*pane) && list.has(*pane).unwrap()), "with room for {room}");
        let server = list.process(awake);
        failed += usize::from(server.is_err());
        assert!(server.as_ref().map_or(true, |server| *server == Some(process::id())), "{room}: {server:?}");
        let edited = list.edit(asleep, |pane| pane.order += 1);
        failed += usize::from(edited.is_err());
        assert!(edited.as_ref().map_or(true, |edited| *edited), "with room for {room}: {edited:?}");
        drop(hoarded);
    }
    assert!(failed > 4, "it never ran out of them");
    assert_eq!(of(list.read()).unwrap(), panes);
    std::fs::remove_dir_all(list.state()).unwrap();
}
