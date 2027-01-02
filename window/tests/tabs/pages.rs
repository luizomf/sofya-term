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

/// Names that a shell, a list of options or `open` itself would take for something else.
const ODD: [&str; 5] = ["-a Calculator", "$(touch ran)", "a;touch ran;.command", "%2e%2e", "à long name #1"];

#[test]
fn a_file_is_only_shown_in_its_folder_whatever_its_name_and_not_from_a_far_tab() {
    let (mut app, machines) = App::with_machines("file", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.say("text mkdir odd; cd odd");
    let folder = app.place();
    for name in ODD {
        fs::write(folder.join(name), "").unwrap();
        fs::set_permissions(folder.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shown = |name: &str| format!("-R {}", folder.join(name).display());
    for name in ODD {
        let _ = fs::remove_file(app.folder.join("opened"));
        app.click_on(&format!("./{name}"), |app| !app.opened().is_empty());
        assert_eq!(app.opened()[0], shown(name));
    }
    assert!(!folder.join("ran").exists());

    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    fs::write(machines[0].home().join("there.png"), "").unwrap();
    fs::remove_file(app.folder.join("opened")).unwrap();
    app.hear_labels();
    let said = |app: &App| fs::read_to_string(app.folder.join("labels")).unwrap();
    app.click_on("there.png", |app| said(app).contains("that file is on box"));
    assert_eq!(app.opened(), [""; 0]);
}
