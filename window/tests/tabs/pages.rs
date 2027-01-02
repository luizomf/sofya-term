//! A click on a page that a machine serves only to itself, in a tab of that machine: it opens in the browser of this
//! one, through the ssh of the tab.

use std::{
    io::Read as _,
    net::{TcpListener, TcpStream},
};

use super::{far::until, *};

impl App {
    /// What the app had the system open.
    pub(super) fn opened(&self) -> Vec<String> {
        let opened = fs::read_to_string(self.folder.join("opened")).unwrap_or_default();
        opened.lines().map(ToOwned::to_owned).collect()
    }

    /// Fills the tab in front with this address, and clicks on it with Command down until something `happens`.
    pub(super) fn click_on(&mut self, address: &str, happens: impl Fn(&Self) -> bool) {
        self.say(&format!("text clear; yes '{address}' | head -20; sleep 1000"));
        let end = Instant::now() + PATIENCE;
        while !happens(self) {
            assert!(Instant::now() < end, "{address} doesn't open: {:?}", self.opened());
            self.say("point 60 150");
            thread::sleep(Duration::from_millis(300)); // it asks what is there
            self.say("click 60 150 command");
            thread::sleep(Duration::from_millis(700));
        }
        self.press("8 c", "control");
    }

    /// The address that opens by such a click. Until a slow shell clears its screen the last address is still there,
    /// and a click opens that. Only the path tells them apart, since the port may have been replaced.
    pub(super) fn open_by_click(&mut self, address: &str) -> String {
        let path = |address: &str| address.splitn(4, '/').nth(3).map(ToOwned::to_owned);
        let wanted = path(address);
        let opened = |app: &Self| app.opened().into_iter().find(|opened| path(opened) == wanted);
        let _ = fs::remove_file(self.folder.join("opened"));
        self.click_on(address, |app| opened(app).is_some());
        opened(self).unwrap()
    }
}

#[test]
fn a_page_of_another_machine_opens_by_a_port_of_this_one_and_one_of_here_as_it_is() {
    let (mut app, machines) = App::with_machines("page", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let address = format!("http://localhost:{port}/a?b=1");
    assert_eq!(app.open_by_click(&address), address, "a tab of here");

    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    // The port is also taken here, by the server itself, so this machine gives another.
    let opened = app.open_by_click(&address);
    let given: u16 = opened.strip_prefix("http://localhost:").unwrap().strip_suffix("/a?b=1").unwrap().parse().unwrap();
    assert_ne!(given, port);
    assert_eq!(app.open_by_click(&address), opened, "by the port that it has");
    server.set_nonblocking(true).unwrap();
    while server.accept().is_ok() {} // those that only looked
    server.set_nonblocking(false).unwrap();
    let mut browser = TcpStream::connect(("127.0.0.1", given)).unwrap();
    browser.set_read_timeout(Some(PATIENCE)).unwrap();
    server.accept().unwrap().0.write_all(b"there").unwrap();
    let mut said = String::new();
    browser.read_to_string(&mut said).unwrap();
    assert_eq!(said, "there");
    assert_eq!(app.open_by_click("https://example.com/a"), "https://example.com/a", "that's no page of the machine");

    // An address of that machine never opens as one of this machine.
    drop(server);
    fs::remove_file(app.folder.join("opened")).unwrap();
    let began = Instant::now();
    app.click_on(&address, |_| began.elapsed() > Duration::from_secs(4));
    assert_eq!(app.opened(), [""; 0]);

    app.close_tab();
    app.until_tabs("only this machine", &[&here]);
    let is_open = || TcpStream::connect(("127.0.0.1", given)).is_ok();
    until("the port is let go of", || !is_open(), String::new);
}

/// Has the shells of this home say that the editor is this one, which writes down what it gets. It has the name of one
/// that takes a line.
fn put_editor(home: &Path) {
    let script = "#!/bin/sh\nfor word do printf '%s\\0' \"$word\"; done >> \"$HOME/edited\"\nexec cat\n";
    fs::write(home.join("nano"), script).unwrap();
    fs::set_permissions(home.join("nano"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "export EDITOR=\"$HOME/nano\"\n").unwrap();
}

/// What the editor got first. A slow one may have been clicked twice.
fn edited(home: &Path) -> Vec<String> {
    let edited = fs::read_to_string(home.join("edited")).unwrap_or_default();
    edited.split_terminator('\0').take(2).map(ToOwned::to_owned).collect()
}

/// Would run something in a shell.
const ODD: &str = "a;touch ran;$(touch ran).command";

#[test]
fn a_click_on_a_path_opens_the_file_beside_and_the_system_opens_nothing() {
    let mut app = App::open("beside");
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    let (folder, home) = (app.place(), app.folder.join("home"));
    put_editor(&home);
    fs::write(folder.join(ODD), "text").unwrap();
    fs::set_permissions(folder.join(ODD), fs::Permissions::from_mode(0o755)).unwrap();
    app.click_on(&format!("./{ODD}:12"), |_| edited(&home).len() == 2);
    assert_eq!(edited(&home), ["+12", folder.join(ODD).to_str().unwrap()]);
    let (panes, splits) = app.list.read_windows().unwrap();
    let windows = sofya_panes::Windows::of(&panes, &splits);
    assert!(windows.of_pane(1).unwrap().panes().any(|pane| pane.number == 2), "in the same window");
    assert_eq!(app.opened(), [""; 0]);
    assert!(!folder.join("ran").exists() && !home.join("ran").exists());
}

#[test]
fn a_click_on_a_path_in_a_tab_of_another_machine_opens_the_file_there() {
    let (mut app, machines) = App::with_machines("beside-far", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    let home = machines[0].home();
    assert_eq!(app.place(), home);
    put_editor(&home);
    fs::write(home.join(ODD), "text").unwrap();
    app.click_on(&format!("./{ODD}:12"), |_| edited(&home).len() == 2);
    assert_eq!(edited(&home), ["+12", home.join(ODD).to_str().unwrap()]);
    assert!(machines[0].numbers().len() > 1, "{:?}", machines[0].numbers());
    assert_eq!((app.opened(), edited(&app.folder.join("home"))), (vec![], vec![]), "nothing of this machine");
    // Each click leaves the editors of the last ones alone, until the tab itself says that it's full.
    app.hear_labels();
    let said = |app: &App| fs::read_to_string(app.folder.join("labels")).unwrap();
    app.click_on(&format!("./{ODD}"), |app| said(app).contains("there's no room here"));
    assert!(!home.join("ran").exists());
}
