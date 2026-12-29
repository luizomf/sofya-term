//! When the app calls its user for an agent, wherever its window is. What macOS would show goes to a file: see hide.m.

use super::{far::far, *};

/// Says how it is as an agent does, and when it stops it also rings and notifies, a little later. `ask gone` waits until
/// somebody lets it go on, by that name.
const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
echo > "$1"
while read -r line; do
  say 'state=working'
  until [ "${line#* }" = now ] || [ -e "$1.${line#* }" ]; do sleep 0.05; done
  case $line in
    ask*) say 'state=blocked:kind=question:msg=dGVhPw=='; sleep 1.5; printf '\a\033]777;notify;Agent;It waits\a' ;;
    *) say 'state=done' ;;
  esac
  echo "$line" >> "$1"
done
"#;
/// For a call that shouldn't come, that of its bell or of its notification included.
const LONG_ENOUGH: Duration = Duration::from_secs(1);
/// So that what comes next isn't taken for an answer to the Enter that began it.
const SETTLED: Duration = Duration::from_millis(1500);

impl App {
    /// What its user was told, a line for each time.
    fn called(&self) -> Vec<String> {
        let said = fs::read_to_string(self.folder.join("called")).unwrap_or_default();
        said.lines().map(ToOwned::to_owned).collect()
    }

    fn until_called(&self, what: &str, wanted: &[&str]) {
        far::until(what, || self.called() == wanted, || format!("{:?}", self.called()));
        thread::sleep(LONG_ENOUGH);
        assert_eq!(self.called(), wanted, "{what}, and nothing else");
    }

    /// Has an agent run in the tab that shows. Returns the file where it writes what it's done with.
    fn begin_agent(&mut self) -> PathBuf {
        let (agent, log) = (self.folder.join("agent"), self.folder.join("log"));
        fs::write(&agent, AGENT).unwrap();
        self.say(&format!("text /bin/sh {} {}", agent.display(), log.display()));
        far::until("the agent is there", || log.exists(), String::new);
        thread::sleep(SETTLED);
        log
    }
}

/// Whatever waits for this goes on.
fn let_go(log: &Path, name: &str) {
    fs::write(log.with_extension(name), "").unwrap();
}

fn until_logged(log: &Path, line: &str) {
    let read = || fs::read_to_string(log).unwrap_or_default();
    far::until(line, || read().ends_with(&format!("{line}\n")), read);
}

#[test]
fn an_agent_calls_once_for_whoever_gave_it_something_and_never_for_a_command() {
    let mut app = App::open("calls");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    let log = app.begin_agent();
    app.say("focus");
    app.say("text ask now");
    until_logged(&log, "ask now");
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.called(), [""; 0], "they look at it");

    // In the same tab: the one that they left has none, and goes on.
    app.say("text ask gone");
    app.call_panel();
    app.say("text garden");
    app.until("they went away", &["garden"], 2);
    let_go(&log, "gone");
    let call = format!("1|bash · {first}||Needs you: tea?");
    app.until_called("it needs them", &[&call]);

    // By a command, as another agent does: an answer, and long after their Enter, something of its own.
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "go now"]);
    until_logged(&log, "go now");
    thread::sleep(4 * SETTLED);
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "ask now"]);
    until_logged(&log, "ask now");
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.called().len(), 1, "that's for whoever typed it");

    app.say("answer 1");
    app.until("a click goes there, in the same tab", &[&first], 1);
    app.say("text go now"); // the answer to that question, which isn't theirs
    thread::sleep(SETTLED);
    app.say("text ask later");
    app.open_tab();
    app.until("in another tab", &[&first, &format!("{first}-2")], 3);
    app.until_the_shell_answers();
    let_go(&log, "later");
    far::until("again", || app.called().len() == 2, || format!("{:?}", app.called()));

    // What isn't an agent speaks for itself.
    let oven = log.with_extension("oven");
    let bakes = format!("until [ -e {} ]; do sleep 0.05; done", oven.display());
    app.say(&format!("text {bakes}; printf '\\033]777;notify;Oven;Ready\\a'"));
    app.press("18 1", "command");
    app.until("they went away again", &[&first, &format!("{first}-2")], 1);
    let_go(&log, "oven");
    far::until("the oven", || app.called().len() == 3, || format!("{:?}", app.called()));
    assert!(app.called()[2].starts_with("3|Oven|") && app.called()[2].ends_with("|Ready"), "{:?}", app.called());
}

/// Both know of the window, and each has a tab of it.
#[test]
fn only_the_app_where_they_typed_calls() {
    let (mut near, _machines) = App::with_machines("call", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    let log = near.begin_agent();
    thread::sleep(4 * SETTLED); // or what comes next would be what that Enter began
    let mut other = near.beside("caller");
    let own = sofya_panes::name_after(Some(&other.folder));
    other.until("the other opens", &[&own], 1);
    other.until_the_shell_answers();
    other.type_in("--host box");
    other.until_tabs("it goes there", &[&own, &App::there(1, &first)]);
    // What's typed before there's a way is lost.
    far::until(
        "it's typed there",
        || {
            other.say("text go now");
            thread::sleep(Duration::from_millis(500));
            fs::read_to_string(&log).is_ok_and(|log| log.contains("go now"))
        },
        String::new,
    );
    thread::sleep(SETTLED);
    other.say("text ask gone");
    other.press("18 1", "command");
    other.until_the_shell_answers(); // so they went away
    let_go(&log, "gone");
    until_logged(&log, "ask gone");
    let call = format!("{}|bash · {first} · box||Needs you: tea?", far(1, 1));
    other.until_called("it needs them", &[&call]);
    assert_eq!(near.called(), [""; 0], "nobody typed here");
}
