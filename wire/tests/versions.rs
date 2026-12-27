//! What was said once keeps its bytes, or shells and windows of different builds stop understanding each
//! other. Those bytes are in `version*.bin`.

use sofya_wire::{
    Act, Action, Button, Cell, Colors, Cursor, Extras, Key, Layer, Line, Link, Look, Matches, Notice, Overline,
    Placement, Pointer, Progress, Reply, Request, Rest, Scroll, Seek, Shape, Size, Span, State, Underline, Update,
    pack,
};

/// Whoever changes one of these leaves the shells that run without a window. The bytes are from
/// the last build that spoke version 2 alone.
#[test]
fn what_version_2_said_keeps_its_bytes() {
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
    let pointer = Pointer { act: Act::Wheel(-3), at: [300, -5], shift: false, ctrl: true, alt: false };
    let click = Pointer { act: Act::Press(Button::Right), ..pointer };
    let requests = [
        Request::Attach { version: 2, size, colors: Box::new(colors) },
        Request::Key(key),
        Request::Text("é".into()),
        Request::Paste("a\n".into()),
        Request::Pointer(pointer),
        Request::Pointer(click),
        Request::Copy,
        Request::Find([3, 400]),
        Request::Focus(true),
        Request::Resize(size),
    ];
    assert!(requests.iter().all(|request| request.since() == 2));
    let look = Look { wide: true, bold: false, italic: true, strikethrough: false };
    let underline = Some((Underline::Curly, [1, 2, 3]));
    let cell = Cell { text: "日".into(), look, fg: [9; 3], bg: Some([8; 3]), underline };
    let cursor = Cursor { col: 1, row: 2, shape: Shape::Bar, blinking: true, color: [5; 3] };
    let update = Update {
        cols: 2,
        rows: 1,
        background: [1; 3],
        foreground: [2; 3],
        cursor: Some(cursor),
        title: "vim".into(),
        lines: vec![Line { row: 0, selected: Some([0, 1]), cells: vec![cell, Cell::default()] }],
        parsing: std::time::Duration::new(1, 300),
    };
    let link = Link { address: "https://a.b".into(), start: [1, 2], cells: 300 };
    let replies = [
        Reply::Update(update),
        Reply::Clipboard("x".into()),
        Reply::Link(Some(link)),
        Reply::Link(None),
        Reply::Refused("no".into()),
    ];
    assert!(replies.iter().all(|reply| reply.since() == 2));
    let mut bytes = vec![];
    for request in &requests {
        pack(request, &mut bytes).unwrap();
    }
    for reply in &replies {
        pack(reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version2.bin"));
}

/// The same for what came with version 3, as it was when it was first installed.
#[test]
fn what_version_3_said_keeps_its_bytes() {
    let requests = [
        Request::PasteAnyway("a\nb".into()),
        Request::Clear,
        Request::SelectAll,
        Request::Scroll(Scroll::Top),
        Request::Scroll(Scroll::Bottom),
        Request::Scroll(Scroll::PageUp),
        Request::Scroll(Scroll::PageDown),
    ];
    let progress = |state, percent| Some(Progress { state, percent });
    let placement =
        |layer| Placement { picture: 1 << 41 | 7, layer, at: [-3, 300], size: [640, 480], from: [[1, 2], [320, 240]] };
    let placements = [Layer::Back, Layer::BelowText, Layer::AboveText].map(placement).into();
    let extras = [
        Extras { caret: Some([3, 200]), progress: progress(State::Going, Some(50)), placements },
        Extras { progress: progress(State::Failed, None), ..Extras::default() },
        Extras { progress: progress(State::Paused, Some(100)), ..Extras::default() },
    ];
    let replies = [
        Reply::Risky("a\nb".into()),
        Reply::Bell,
        Reply::Notice(Notice { title: "é".into(), body: "done".into() }),
        Reply::Pixels { picture: 1 << 41 | 7, size: [1, 2], pixels: vec![0, 127, 128, 255, 1, 2, 3, 4] },
    ];
    assert!(requests.iter().all(|request| request.since() == 3));
    assert!(replies.iter().all(|reply| reply.since() == 3));
    let mut bytes = vec![];
    for request in &requests {
        pack(request, &mut bytes).unwrap();
    }
    for extras in extras {
        pack(&Reply::Screen(Update::default(), extras), &mut bytes).unwrap();
    }
    for reply in &replies {
        pack(reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version3.bin"));
}

/// And with version 4.
#[test]
fn what_version_4_said_keeps_its_bytes() {
    let requests =
        [Request::Search("é".into()), Request::Seek(Seek::Older), Request::Seek(Seek::Newer), Request::Selected];
    let span = |current| Span { row: 300, cols: [2, 200], current };
    let matches = Matches { total: 70_000, current: Some(300), spans: vec![span(true), span(false)], looking: true };
    let replies = [
        Reply::Searched(Update::default(), Extras::default(), matches),
        Reply::Searched(Update::default(), Extras::default(), Matches::default()),
        Reply::Selected("é".into()),
    ];
    assert!(requests.iter().all(|request| request.since() == 4));
    assert!(replies.iter().all(|reply| reply.since() == 4));
    let mut bytes = vec![];
    for request in &requests {
        pack(request, &mut bytes).unwrap();
    }
    for reply in &replies {
        pack(reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version4.bin"));
}

/// And with version 5.
#[test]
fn what_version_5_said_keeps_its_bytes() {
    let key = Key {
        code: "KeyS".into(),
        action: Action::Press,
        shift: false,
        ctrl: false,
        alt: false,
        plain: Some('s'),
        text: None,
    };
    let pointer = Pointer { act: Act::Sideways(-3), at: [300, -5], shift: false, ctrl: false, alt: true };
    let requests = [
        Request::Command(key),
        Request::Pointer(pointer),
        Request::Scroll(Scroll::PromptUp),
        Request::Scroll(Scroll::PromptDown),
    ];
    let rest = Rest { too_many: true, overlines: vec![Overline { row: 300, cols: [2, 200] }] };
    let replies = [
        Reply::Whole(Update::default(), Extras::default(), Some(Matches::default()), Rest::default()),
        Reply::Whole(Update::default(), Extras::default(), None, rest),
    ];
    assert!(requests.iter().all(|request| request.since() == 5));
    assert!(replies.iter().all(|reply| reply.since() == 5));
    let mut bytes = vec![];
    for request in &requests {
        pack(request, &mut bytes).unwrap();
    }
    for reply in &replies {
        pack(reply, &mut bytes).unwrap();
    }
    assert_eq!(bytes, include_bytes!("version5.bin"));
}
