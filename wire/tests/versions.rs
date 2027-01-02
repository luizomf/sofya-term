//! The messages of each version keep their bytes, which are in `version*.bin`. Otherwise shells and windows of
//! different builds couldn't talk to each other.

use std::time::Duration;

use sofya_wire::{
    Act, Action, Activity, Button, Capture, Cell, Colors, Cursor, Details, Doing, How, Key, Layer, Line, Link, Look,
    Matches, Notice, Part, Past, Placement, Pointer, Progress, Reply, Request, Rows, Screen, Scroll, Scrolled, Seek,
    Shape, Size, Span, Stand, State, Status, Step, Stop, Typing, Underline, Until, pack,
};

/// Don't change these bytes, or the app loses its way to the shells that run now. A new message goes in a new version,
/// with its own file.
#[test]
fn what_version_1_said_keeps_its_bytes() {
    let mut bytes = vec![];
    for request in requests() {
        pack(&request, &mut bytes).unwrap();
    }
    for reply in replies() {
        pack(&reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version1.bin"));
}

#[test]
fn what_version_2_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for reply in [Reply::Alternate(false), Reply::Alternate(true)] {
        pack(&reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version2.bin"));
}

#[test]
fn what_version_3_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for request in requests_of_commands() {
        pack(&request, &mut bytes).unwrap();
    }
    for reply in replies_to_commands() {
        pack(&reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version3.bin"));
}

#[test]
fn what_version_4_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for ssh in [None, Some(vec!["ssh".into(), "box".into()])] {
        pack(&Reply::Asks { token: "a1".into(), ssh }, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version4.bin"));
}

#[test]
fn what_version_5_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for scrolled in [Scrolled { above: 0, below: 300 }, Scrolled { above: 70_000, below: 0 }] {
        pack(&Reply::Scrolled(scrolled), &mut bytes).unwrap();
    }
    for reports in [false, true] {
        let details = Details { at_prompt: Some(false), activity: Activity::Working };
        pack(&Reply::Reported { details: Box::new(details), reports, printed: 1_800_000_000_000 }, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version5.bin"));
}

#[test]
fn what_version_6_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for words in ["", "é · b"] {
        pack(&Reply::Doing(Doing { words: words.into(), since: 1_800_000_000_000 }), &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version6.bin"));
}

#[test]
fn what_version_7_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for (by_hand, seen) in [(false, true), (true, false)] {
        pack(&Reply::Past(Past { by_hand, seen }), &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version7.bin"));
}

#[test]
fn what_version_8_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for direct in [false, true] {
        pack(&Reply::Direct(direct), &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version8.bin"));
}

#[test]
fn what_version_9_added_keeps_its_bytes() {
    let steps = vec![Step::Paste("é\n".into())];
    let typing = Typing { steps, patience: Some(10_000), anyway: false, awaited: true };
    let mut bytes = vec![];
    pack(&Request::Tell(Box::new(typing)), &mut bytes).unwrap();
    assert_eq!(bytes, include_bytes!("version9.bin"));
}

#[test]
fn what_version_10_added_keeps_its_bytes() {
    let mut bytes = vec![];
    pack(&Reply::Waited { turn: 300, how: How::Quiet, mixed: false }, &mut bytes).unwrap();
    assert_eq!(bytes, include_bytes!("version10.bin"));
}

#[test]
fn what_version_11_added_keeps_its_bytes() {
    let mut bytes = vec![];
    for touched in [false, true] {
        pack(&Reply::Touched(touched), &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version11.bin"));
}

#[test]
fn what_version_12_added_keeps_its_bytes() {
    let mut bytes = vec![];
    pack(&Request::Ahead, &mut bytes).unwrap();
    let stand = Stand { age: 300, top: 70_000, moves: 2, scrolls: true };
    let line = Line { row: 1, selected: None, overlines: vec![[0, 1]], cells: vec![Cell::default()] };
    let rows = Rows { age: 300, first: 69_000, lines: vec![line], prompts: vec![69_001], keep: 69_000..70_000 };
    for reply in [Reply::Stands(stand), Reply::Rows(Box::new(rows))] {
        pack(&reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version12.bin"));
}

#[test]
fn what_version_13_added_keeps_its_bytes() {
    let mut bytes = vec![];
    pack(&Request::FindAny([300, 2]), &mut bytes).unwrap();
    assert_eq!(bytes, include_bytes!("version13.bin"));
}

fn requests_of_commands() -> Vec<Request> {
    let enter = Key {
        code: "Enter".into(),
        action: Action::Press,
        shift: false,
        ctrl: true,
        alt: false,
        plain: None,
        text: None,
    };
    let steps = vec![Step::Paste("é\n".into()), Step::Text("a".into()), Step::Key(enter)];
    let typing = Typing { steps, patience: Some(10_000), anyway: false, awaited: true };
    let bare = Typing { steps: vec![], patience: None, anyway: true, awaited: false };
    let capture = |part, joined| Request::Capture(Capture { part, joined, colored: !joined });
    let waits = [Until::Stop, Until::Text("é".into())].map(Request::Wait);
    let others = [
        Request::Type(Box::new(typing)),
        Request::Type(Box::new(bare)),
        capture(Part::Rows([None, Some(-300)]), true),
        capture(Part::Output, false),
        Request::Follow,
    ];
    waits.into_iter().chain(others).collect()
}

fn replies_to_commands() -> Vec<Reply> {
    let blocked = Stop::Blocked { kind: "permission".into(), why: "é".into() };
    let stops = [Stop::Idle, Stop::Ended(-1), Stop::Done("a".into()), Stop::Error("b".into()), blocked, Stop::Gone];
    let hows = stops.map(How::Stopped).into_iter().chain([How::Appeared]);
    let details = [
        Details { at_prompt: Some(true), activity: Activity::Stopped(Stop::Ended(1)) },
        Details { at_prompt: Some(false), activity: Activity::Working },
        Details { at_prompt: None, activity: Activity::Untold },
    ];
    let first = [
        Reply::Typed(300),
        Reply::Held,
        Reply::Failed("no".into()),
        Reply::Captured { text: "é".into(), is_cut: true },
    ];
    let hows = hows.map(|how| Reply::Waited { turn: 300, how, mixed: false });
    first.into_iter().chain(hows).chain(details.map(|details| Reply::Details(Box::new(details)))).collect()
}

fn requests() -> Vec<Request> {
    let size = Size { cols: 80, rows: 24, cell: [10, 20] };
    let colors = Colors { foreground: [1, 2, 3], background: [4, 5, 6], cursor: [7, 8, 9], palette: [[10; 3]; 16] };
    let key = Key {
        code: "KeyA".into(),
        action: Action::Repeat,
        shift: true,
        ctrl: false,
        alt: true,
        plain: Some('a'),
        text: Some("A".into()),
    };
    let command = Key { action: Action::Press, text: None, ..key.clone() };
    let let_go = Key { action: Action::Release, plain: None, ..key.clone() };
    let pointer = |act| Request::Pointer(Pointer { act, at: [300, -5], shift: false, ctrl: true, alt: false });
    let scroll = [Scroll::Top, Scroll::Bottom, Scroll::PageUp, Scroll::PageDown, Scroll::PromptUp, Scroll::PromptDown];
    let acts = [
        Act::Press(Button::Left),
        Act::Press(Button::Middle),
        Act::Release(Button::Right),
        Act::Move,
        Act::Wheel(-3),
        Act::Sideways(3),
    ];
    let first = [
        Request::Hello(1),
        Request::Attach { size, colors: Box::new(colors) },
        Request::Detach,
        Request::Seen,
        Request::Watch,
        Request::Key(key),
        Request::Key(let_go),
        Request::Command(command),
        Request::Text("é".into()),
        Request::Paste("a\n".into()),
        Request::PasteAnyway("a\nb".into()),
        Request::Copy,
        Request::Find([3, 400]),
        Request::Focus(true),
        Request::Resize(size),
        Request::Clear,
        Request::SelectAll,
        Request::Search("é".into()),
        Request::Seek(Seek::Older),
        Request::Seek(Seek::Newer),
        Request::Selected,
    ];
    first.into_iter().chain(acts.map(pointer)).chain(scroll.map(Request::Scroll)).collect()
}

fn replies() -> Vec<Reply> {
    let link = Link { address: "https://a.b".into(), start: [1, 2], cells: 300 };
    let status = Status {
        shell: Some(70_000),
        folder: Some("/a folder".into()),
        programs: vec!["sh".into(), "vim".into()],
        title: "vim".into(),
        shown: false,
        printed: true,
        rang: true,
    };
    let screen = Screen {
        cols: 2,
        rows: 1,
        background: [1; 3],
        foreground: [2; 3],
        cursor: Some(cursor(Shape::Bar)),
        caret: Some([3, 200]),
        title: "vim".into(),
        progress: Some(Progress { state: State::Going, percent: Some(50) }),
        lines: vec![line()],
        placements: [Layer::Back, Layer::BelowText, Layer::AboveText].map(placement).into(),
        matches: Some(matches()),
        too_many: true,
        parsing: Duration::new(1, 300),
    };
    let shapes = [Shape::Block, Shape::HollowBlock, Shape::Underline];
    let halted = [State::Failed, State::Paused].map(|state| Progress { state, percent: None });
    let screens = shapes.map(|shape| Screen { cursor: Some(cursor(shape)), ..Screen::default() });
    let screens = screens.into_iter().chain(halted.map(|state| Screen { progress: Some(state), ..Screen::default() }));
    let first = [
        Reply::Refused("no".into()),
        Reply::Screen(Box::new(screen)),
        Reply::Pixels { picture: 1 << 41 | 7, size: [1, 2], pixels: vec![0, 127, 128, 255, 1, 2, 3, 4] },
        Reply::Taken,
        Reply::Status(Box::new(status)),
        Reply::Status(Box::default()),
        Reply::Clipboard("x".into()),
        Reply::Selected("é".into()),
        Reply::Link(Some(link)),
        Reply::Link(None),
        Reply::Risky("a\nb".into()),
        Reply::Bell,
        Reply::Notice(Notice { title: "é".into(), body: "done".into() }),
    ];
    first.into_iter().chain(screens.map(|screen| Reply::Screen(Box::new(screen)))).collect()
}

const fn cursor(shape: Shape) -> Cursor {
    Cursor { col: 1, row: 2, shape, blinking: true, color: [5; 3] }
}

const fn placement(layer: Layer) -> Placement {
    Placement { picture: 1 << 41 | 7, layer, at: [-3, 300], size: [640, 480], from: [[1, 2], [320, 240]] }
}

fn matches() -> Matches {
    let span = |current| Span { row: 300, cols: [2, 200], current };
    Matches { total: 70_000, current: Some(300), spans: vec![span(true), span(false)], looking: true }
}

/// With a cell for each kind of underline.
fn line() -> Line {
    let look = Look { wide: true, bold: false, italic: true, strikethrough: false };
    let kinds = [Underline::Single, Underline::Double, Underline::Curly, Underline::Dotted, Underline::Dashed];
    let cell =
        |kind| Cell { text: "日".into(), look, fg: [9; 3], bg: Some([8; 3]), underline: Some((kind, [1, 2, 3])) };
    let cells = kinds.map(cell).into_iter().chain([Cell::default()]).collect();
    Line { row: 0, selected: Some([0, 1]), overlines: vec![[2, 200]], cells }
}
