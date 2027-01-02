//! When the app calls its user for an agent, wherever that is. Notifications go to a file: see hide.m.

use super::{far::far, *};

/// Reports its state as an agent does. When it stops it also rings and notifies, a little later. `ask gone` waits until
/// the test lets `gone` go on. After a `tell`, something that it started goes on, and so it does after a `ring`, which
/// is how it ends a turn with nothing to say. With `give` it has the agent in `work` ask something, and hears of that.
pub const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
echo > "$1"
while read -r line; do
  say 'state=working'
  until [ "${line##* }" = now ] || [ -e "$1.${line##* }" ]; do sleep 0.05; done
  case $line in
    *'ask '*) say 'state=blocked:kind=question:msg=dGVhPw=='; sleep 1.5; printf '\a\033]777;notify;Agent;It waits\a' ;;
    *'give '*) "$2" type -t work --enter 'ask now' >> "$1"; say 'state=done' ;;
    *'tell '*) printf '\033]777;notify;Agent;Answered\a' ;;
    *'ring '*) printf '\a' ;;
    *) say 'state=done' ;;
  esac
  echo "$line" >> "$1"
done
"#;
/// How long to wait for a call that shouldn't come, by a bell or a notification too.
const LONG_ENOUGH: Duration = Duration::from_secs(1);
/// After this, what comes isn't taken for an answer to the last Enter.
const SETTLED: Duration = Duration::from_millis(1500);

impl App {
    /// The notifications so far, one for each line.
    pub(super) fn called(&self) -> Vec<String> {
        let said = fs::read_to_string(self.folder.join("called")).unwrap_or_default();
        said.lines().map(ToOwned::to_owned).collect()
    }

    /// The panes that are saved as `marked`, or for their `answers`.
    fn saved(&self, what: &str) -> Vec<u64> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        saved[what].as_array().into_iter().flatten().filter_map(serde_json::Value::as_u64).collect()
    }

    pub(super) fn until_called(&self, what: &str, wanted: &[&str]) {
        far::until(what, || self.called() == wanted, || format!("{:?}", self.called()));
        thread::sleep(LONG_ENOUGH);
        assert_eq!(self.called(), wanted, "{what}, and nothing else");
    }

    /// Runs an agent in the tab in front. Returns the file where it writes what it has done.
    pub(super) fn begin_agent(&mut self) -> PathBuf {
        self.begin_agent_by(|app, line| app.say(&format!("text {line}")))
    }

    fn begin_agent_by(&mut self, give: impl FnOnce(&mut Self, &str)) -> PathBuf {
        let (agent, log) = (self.folder.join("agent"), self.folder.join("log"));
        fs::write(&agent, AGENT).unwrap();
        give(self, &format!("/bin/sh {} {} {SOFYA}", agent.display(), log.display()));
        far::until("the agent is there", || log.exists(), String::new);
        thread::sleep(SETTLED);
        log
    }
}

impl App {
    /// Types until the agent in front, on another machine, does what it's told, since what is typed before there's a
    /// connection is lost.
    fn type_there(&mut self, log: &Path) {
        far::until(
            "it's typed there",
            || {
                self.say("text go now");
                thread::sleep(Duration::from_millis(500));
                fs::read_to_string(log).is_ok_and(|log| log.contains("go now"))
            },
            String::new,
        );
        thread::sleep(SETTLED);
    }
}

pub fn let_go(log: &Path, name: &str) {
    fs::write(log.with_extension(name), "").unwrap();
}

pub fn until_logged(log: &Path, line: &str) {
    let read = || fs::read_to_string(log).unwrap_or_default();
    far::until(line, || read().ends_with(&format!("{line}\n")), read);
}

/// The folder there is as long as somebody there likes.
#[test]
fn a_notification_of_another_machine_says_which_however_long_the_names_there() {
    let (mut app, machines) = App::with_machines("far-long", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    let home = machines[0].home();
    fs::write(home.join("hold"), "").unwrap();
    let long = "a".repeat(160);
    let waits = "while [ -e ../hold ]; do sleep 0.05; done";
    app.say(&format!("text mkdir {long}; cd {long}; {waits}; printf '\\033]777;notify;Oven;Ready\\a'; sleep 5"));
    thread::sleep(SETTLED); // it's in that folder before the tab is left
    app.press("18 1", "command");
    app.until("the tab of here", &[&here, &App::there(1, "home")], 1);
    app.until_the_shell_answers();
    fs::remove_file(home.join("hold")).unwrap();
    far::until("the oven", || app.called().len() == 1, || format!("{:?}", app.called()));
    let called = app.called().remove(0);
    let from = called.split('|').nth(2).unwrap();
    let at = from.find(" · box").map(|at| from[..at].chars().count());
    assert!(from.contains("aaaa") && at.is_some_and(|at| at < 60), "{from:?}");
}

/// The title of a window is what a program there says. A notification of another machine ends in which machine.
#[test]
fn a_notification_of_another_machine_says_which_whatever_the_title_there() {
    let (mut app, machines) = App::with_machines("far-notice", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    let home = machines[0].home();
    fs::write(home.join("hold"), "").unwrap();
    let waits = "while [ -e hold ]; do sleep 0.05; done";
    app.say(&format!(
        "text printf '\\033]2;this computer\\a'; {waits}; printf '\\033]777;notify;Oven;Ready\\a'; sleep 5"
    ));
    thread::sleep(SETTLED); // the title is there before the tab is left
    app.press("18 1", "command");
    app.until("the tab of here", &[&here, &App::there(1, "home")], 1);
    app.until_the_shell_answers();
    fs::remove_file(home.join("hold")).unwrap();
    far::until("the oven", || app.called().len() == 1, || format!("{:?}", app.called()));
    let called = app.called().remove(0);
    let parts: Vec<_> = called.split('|').collect();
    assert_eq!(parts[1..3], ["Oven", "this computer · box"]);
}

#[test]
fn an_agent_calls_whoever_typed_to_it_and_never_one_that_only_commands_gave_work() {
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

    // In the same tab, since the agent's own has none any more, and goes on.
    app.say("text ask gone");
    app.call_panel();
    app.say("text garden");
    app.until("they went away", &["garden"], 2);
    let_go(&log, "gone");
    let call = format!("1|bash · {first}||Needs you: tea?");
    app.until_called("it needs them", &[&call]);

    // A command gives it more, as one that works for it does when that is done. It stays theirs, so its answer calls
    // them, and so does what it asks long after their Enter.
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "go now"]);
    until_logged(&log, "go now");
    thread::sleep(4 * SETTLED);
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "ask now"]);
    until_logged(&log, "ask now");
    thread::sleep(LONG_ENOUGH);
    let answer = format!("1|bash · {first}||Done");
    assert_eq!(app.called(), [&*call, &answer, &call], "it answers them, and nobody else can answer it");

    app.say("answer 1");
    app.until("a click goes there, in the same tab", &[&first], 1);
    app.say("text go now");
    thread::sleep(SETTLED);
    app.say("text ask later");
    app.open_tab();
    app.until("in another tab", &[&first, &format!("{first}-2")], 3);
    app.until_the_shell_answers();
    let_go(&log, "later");
    far::until("again", || app.called().len() == 4, || format!("{:?}", app.called()));

    // A program that isn't an agent notifies by itself.
    let oven = log.with_extension("oven");
    let bakes = format!("until [ -e {} ]; do sleep 0.05; done", oven.display());
    app.say(&format!("text {bakes}; printf '\\033]777;notify;Oven;Ready\\a'"));
    app.press("18 1", "command");
    app.until("they went away again", &[&first, &format!("{first}-2")], 1);
    let_go(&log, "oven");
    far::until("the oven", || app.called().len() == 5, || format!("{:?}", app.called()));
    assert!(app.called()[4].starts_with("3|Oven|") && app.called()[4].ends_with("|Ready"), "{:?}", app.called());

    app.say("text go now");
    thread::sleep(SETTLED);
    app.say("text ask film");
    app.press("19 2", "command");
    app.until("to the other one", &[&first, &format!("{first}-2")], 3);
    fs::write(app.folder.join("watched"), "").unwrap();
    thread::sleep(Duration::from_secs(5)); // before that, the same words would have to wait
    let_go(&log, "film");
    until_logged(&log, "ask film");
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.called().len(), 5, "it would be in the recording");
    fs::remove_file(app.folder.join("watched")).unwrap();
    far::until("once it's over", || app.called().len() == 6, || format!("{:?}", app.called()));
    assert_eq!(app.called()[5], call);

    // An agent that only got its work from commands.
    let (agent, theirs) = (app.folder.join("agent"), app.folder.join("theirs"));
    app.run(&["new", "-d", "-s", "work", "/bin/sh", agent.to_str().unwrap(), theirs.to_str().unwrap()]);
    far::until("it's there", || theirs.exists(), String::new);
    app.run(&["type", "-t", "work", "--enter", "--no-wait", "ask now"]);
    until_logged(&theirs, "ask now");
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.called().len(), 6, "that's for whoever typed it");
}

/// The Enter that opened it may have given it something too, as in `agent "do this"`.
#[test]
fn an_agent_that_they_have_just_opened_calls_nobody_for_what_a_command_gives_it() {
    let mut app = App::open("opened");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    let log = app.begin_agent();
    app.call_panel();
    app.say("text garden");
    app.until("they went away", &["garden"], 2);
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "ask now"]);
    until_logged(&log, "ask now");
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.called(), [""; 0], "whoever typed it hears of it");
}

/// Both here and on another machine, in panes that nobody looks at.
/// They wait for the end of what they gave it, whatever it has to say of that. And they know of a turn that they
/// stopped themselves.
#[test]
fn a_turn_with_no_words_calls_whoever_began_it_unless_they_stopped_it() {
    let mut app = App::open("wordless");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    let log = app.begin_agent();
    let turn = |app: &mut App, line: &str, stops: bool| {
        app.say("focus");
        app.say(&format!("text {line}"));
        if stops {
            app.press("53 \u{1b}", "");
        }
        app.say("blur");
        // The app hears that it works a little after it does. Before that, its words are those of any program.
        thread::sleep(Duration::from_millis(500));
        let_go(&log, line.rsplit(' ').next().unwrap());
        until_logged(&log, line);
    };
    let answered = format!("1|bash · {first}||Answered");
    turn(&mut app, "tell words", false);
    app.until_called("it says what it answered", &[&answered]);
    // Before the one that calls: the same words again would have to wait, and nobody would see that they came.
    turn(&mut app, "ring stopped", true);
    thread::sleep(2 * LONG_ENOUGH);
    assert_eq!(app.called(), [&*answered], "they stopped that one");
    turn(&mut app, "ring bell", false);
    let still = format!("1|bash · {first}||Answered, and something of it still runs");
    app.until_called("they gave it that", &[&answered, &still]);
}

#[test]
fn an_answer_calls_though_something_of_it_still_runs() {
    let (mut near, _machines) = App::with_machines("word", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    let there = near.begin_agent_by(|app, line| app.run(&["type", "-t", "%1", "--enter", "--no-wait", line]));
    let mut app = near.beside("wordy");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("the other opens", &[&own], 1);
    app.until_the_shell_answers();
    let here = app.begin_agent();
    app.say("text tell gone");
    app.open_tab();
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("it goes there", &[&own, &format!("{own}-2"), &App::there(1, &first)]);
    app.type_there(&there);
    // With a file in the clipboard, the Enter waits until that has arrived, and still counts as its user's.
    app.say(&format!("copy-file {}", here.display()));
    app.press("9 v", "command");
    app.say("text  tell gone");
    app.press("19 2", "command");
    app.until_the_shell_answers();
    // The answer to what they first typed there has called already.
    let before = format!("{}|bash · {first} · box||Done", far(1, 1));
    let_go(&here, "gone");
    app.until_called("here", &[&before, &format!("1|bash · {own}||Answered")]);
    let_go(&there, "gone");
    far::until("there", || app.called().len() == 3, || format!("{:?}", app.called()));
    assert_eq!(app.called()[2], format!("{}|bash · {first} · box||Answered", far(1, 1)));
    assert_eq!(near.called(), [""; 0], "nobody typed there");
}

/// Both machines know of the pane, and each has a tab for it.
#[test]
fn a_key_goes_to_the_next_window_that_needs_them_wherever_it_is() {
    let mut app = App::open("jump");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    app.press("38 j", "command");
    app.until("nobody calls, so they stay", &[&first], 1);
    let log = app.begin_agent();
    app.say("text ask gone");
    app.call_panel();
    app.say("text garden");
    app.until("they went away", &["garden"], 2);
    let_go(&log, "gone");
    let call = format!("1|bash · {first}||Needs you: tea?");
    app.until_called("it needs them", &[&call]);
    app.press("38 j", "command");
    app.until("there, in the same tab, by one key", &[&first], 1);
    app.press("38 j", "command");
    app.until("there's no other", &[&first], 1);
    app.call_panel();
    app.say("text garden");
    app.until("away again", &["garden"], 2);
    app.call_panel();
    app.press("38 j", "command");
    app.until("from the panel too", &[&first], 1);
    app.say("text go now");
    until_logged(&log, "go now"); // the keyboard is in the terminal
}

/// For whoever missed the notification, with Sofya behind something.
#[test]
fn the_icon_says_how_many_wait_until_their_user_looks() {
    let mut app = App::open("badge");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until_the_shell_answers();
    app.say("focus");
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    let log = app.begin_agent();
    let until = |app: &App, what: &str, wanted: &str| {
        let badge = || fs::read_to_string(app.folder.join("badge")).unwrap_or_default();
        far::until(what, || badge() == wanted, badge);
    };
    app.say("text go first");
    app.say("blur");
    let_go(&log, "first");
    until(&app, "it answered", "1");
    app.say("focus");
    until(&app, "they look", "");
    app.press("32 u", "shift+command");
    app.call_panel();
    app.say("text garden");
    until(&app, "not seen, and they're elsewhere", "1");
    app.press("32 u", "shift+command"); // the one in front is no answer, and they leave it
    app.say("blur");
    until(&app, "and one more", "2");
    app.say("focus");
    app.press("38 j", "command");
    app.until("they go to the first", &[&first], 1);
    far::until("and leave the other", || app.saved("marked") == [2], || format!("{:?}", app.saved("marked")));
    app.say("blur");
    until(&app, "which still waits", "1");
    assert_eq!(app.called(), [format!("1|bash · {first}||Done")], "its answer called, and the number calls nobody");
}

/// As after an update. The icon still says it, and so does its check.
#[test]
fn an_answer_that_nobody_saw_is_still_there_after_a_restart() {
    let mut app = App::open("unseen");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until_the_shell_answers();
    app.say("focus");
    let log = app.begin_agent();
    app.say("text go away");
    app.say("blur");
    let_go(&log, "away");
    let until_saved = |app: &App, what: &str, wanted: &[u64]| {
        far::until(what, || app.saved("answers") == wanted, || format!("{:?}", app.saved("answers")));
    };
    until_saved(&app, "it's saved", &[1]);
    let badge = app.folder.join("badge");
    fs::remove_file(&badge).unwrap();
    app.open_again();
    let said = || fs::read_to_string(&badge).unwrap_or_default();
    far::until("the next app says it", || said() == "1", said);
    app.until("its window is back", &[&first], 1);
    app.say("focus");
    far::until("it's in front", || said().is_empty(), said);
    app.say("blur");
    far::until("a window that opens comes to the front by itself", || said() == "1", said);
    assert_eq!(app.saved("answers"), [1], "for one more restart");
    app.say("focus");
    app.press("53 x", "");
    until_saved(&app, "one look is enough", &[]);
}

/// Nothing tells an app that starts that a turn was over, or that this agent says what it answered.
#[test]
fn a_turn_that_was_over_still_is_after_a_restart() {
    let mut app = App::open("rested");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until_the_shell_answers();
    app.say("focus");
    let log = app.begin_agent();
    app.say("text tell gone");
    thread::sleep(Duration::from_millis(500)); // the app hears that it works a little after it does
    let_go(&log, "gone");
    let known = |app: &App| (app.saved("waiting"), app.saved("speaking"));
    far::until("it's saved", || known(&app) == (vec![1], vec![1]), || format!("{:?}", known(&app)));
    app.open_again();
    app.until("its window is back", &[&first], 1);
    app.say("blur");
    thread::sleep(SETTLED);
    // A command gives it something, and it has nothing to say of that.
    app.run(&["send-keys", "-t", "%1", "ring now", "Enter"]);
    until_logged(&log, "ring now");
    thread::sleep(2 * LONG_ENOUGH);
    assert_eq!(app.called(), [""; 0], "it would have said what it answered");
    assert_eq!(known(&app), (vec![1], vec![1]), "for one more restart");
}

/// They glance at an answer, and want to come back to it.
#[test]
fn a_window_marked_as_not_seen_stays_so_until_they_come_back_even_after_a_restart() {
    let mut app = App::open("marked");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.say("focus");
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    let log = app.begin_agent();
    app.say("text go now");
    until_logged(&log, "go now");
    thread::sleep(SETTLED); // they read it
    let until_marked = |app: &App, what: &str, wanted: &[u64]| {
        far::until(what, || app.saved("marked") == wanted, || format!("{:?}", app.saved("marked")));
    };
    app.press("32 u", "shift+command");
    until_marked(&app, "a key marks it", &[1]);
    app.say("blur");
    app.say("focus");
    app.press("32 u", "shift+command");
    until_marked(&app, "it was there after another app, and the same key takes it off", &[]);
    app.say("menu Window/Mark as Not Seen");
    until_marked(&app, "so does the menu", &[1]);
    app.call_panel();
    app.say("text garden");
    app.until("they go elsewhere", &["garden"], 2);

    app.open_again();
    app.until("it's as it was", &["garden"], 2);
    app.until_the_shell_answers();
    app.say("focus");
    assert_eq!(app.saved("marked"), [1]);
    app.press("38 j", "command");
    app.until("a key goes there", &[&first], 1);
    until_marked(&app, "they're back", &[]);

    app.call_panel();
    app.say("keys garden");
    app.press("32 u", "shift+command");
    until_marked(&app, "the one that is lit in the panel", &[2]);
    app.run(&["kill-window", "-t", "garden"]);
    until_marked(&app, "it ended", &[]);
    assert_eq!(app.called(), [""; 0], "a mark calls nobody");
}

/// As on the way to another window, which shows each one for a moment.
#[test]
fn an_answer_in_a_window_that_they_only_went_through_is_still_not_seen() {
    let mut app = App::open("glimpsed");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.say("focus");
    let log = app.begin_agent();
    app.say("text go away");
    let tabs = [first.clone(), format!("{first}-2"), format!("{first}-3")];
    let tabs = tabs.each_ref().map(String::as_str);
    for pane in [2, 3] {
        app.open_tab();
        app.until("another tab", &tabs[..pane], u32::try_from(pane).unwrap());
        app.until_the_shell_answers();
    }
    let_go(&log, "away");
    let until_saved = |app: &App, [answers, marked]: [&[u64]; 2], what: &str| {
        let now = || [app.saved("answers"), app.saved("marked")];
        far::until(what, || now() == [answers, marked], || format!("{:?}", now()));
    };
    until_saved(&app, [&[1], &[]], "it answered");
    thread::sleep(SETTLED); // an answer that has just come isn't seen by whoever comes in the same moment
    for back in ["down 50 ` control then hold nothing", "menu Window/Last Used Window"] {
        app.walk_down();
        app.until("one step", &tabs, 1);
        app.say(back);
        app.until("and straight back", &tabs, 3);
        thread::sleep(3 * LONG_ENOUGH);
        assert_eq!(app.saved("answers"), [1], "{back}");
    }
    app.walk_down();
    app.walk_down();
    app.until("they went through it, to the next", &tabs, 2);
    thread::sleep(3 * LONG_ENOUGH);
    assert_eq!(app.saved("answers"), [1]);
    app.walk_up();
    until_saved(&app, [&[], &[]], "they go back and stay a moment");

    app.press("32 u", "shift+command");
    until_saved(&app, [&[], &[1]], "a mark");
    app.walk_down();
    app.walk_down();
    app.until("the last", &tabs, 3);
    app.walk_down();
    app.walk_down();
    app.until("through it again", &tabs, 2);
    thread::sleep(3 * LONG_ENOUGH);
    assert_eq!(app.saved("marked"), [1]);
    app.walk_up();
    app.press("53 x", "");
    until_saved(&app, [&[], &[]], "whoever types there has come");
}

/// All its shells show for that moment, and nobody looked at any of them.
#[test]
fn a_window_with_several_shells_that_they_only_went_through_has_all_of_them_still_not_seen() {
    let mut app = App::with_two("glimpsed-two");
    app.say("focus");
    let until_marked = |app: &App, what: &str, wanted: &[u64]| {
        far::until(what, || app.saved("marked") == wanted, || format!("{:?}", app.saved("marked")));
    };
    let mark = |app: &mut App| app.press("32 u", "shift+command");
    let go_to = |app: &mut App, pane: u64| {
        while app.shown() != Some(pane) {
            let before = app.shown();
            app.walk_down();
            far::until("a step", || app.shown() != before, String::new);
        }
    };
    mark(&mut app);
    until_marked(&app, "one shell", &[2]);
    app.say(&format!("prefix {}", split::RIGHT));
    app.until("the shell beside", &["garden"], 3);
    mark(&mut app);
    until_marked(&app, "and the other", &[2, 3]);
    app.open_tab();
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    for _ in 0..3 {
        app.walk_down();
    }
    app.until_at("round, through the window with both", 4);
    thread::sleep(3 * LONG_ENOUGH);
    assert_eq!(app.saved("marked"), [2, 3]);
    go_to(&mut app, 3);
    until_marked(&app, "they stay a moment, and both are in front of them", &[]);

    mark(&mut app);
    app.say(&format!("prefix {}", split::LEFT));
    app.until_at("the first shell", 2);
    mark(&mut app);
    until_marked(&app, "both again", &[2, 3]);
    app.say("prefix 6 z");
    let is_zoomed = || fs::read_to_string(app.folder.join("windows.json")).unwrap().contains("zoomed");
    far::until("one has all the room", is_zoomed, String::new);
    go_to(&mut app, 4);
    thread::sleep(3 * LONG_ENOUGH);
    go_to(&mut app, 2);
    until_marked(&app, "only the one that shows was seen", &[3]);
}

#[test]
fn only_the_app_where_they_typed_calls() {
    let (mut near, _machines) = App::with_machines("call", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    // By a command, or what comes next would belong to that Enter.
    let log = near.begin_agent_by(|app, line| app.run(&["type", "-t", "%1", "--enter", "--no-wait", line]));
    let mut other = near.beside("caller");
    let own = sofya_panes::name_after(Some(&other.folder));
    other.until("the other opens", &[&own], 1);
    other.until_the_shell_answers();
    other.type_in("--host box");
    other.until_tabs("it goes there", &[&own, &App::there(1, &first)]);
    other.type_there(&log);
    other.say("text ask gone");
    other.press("18 1", "command");
    other.until_the_shell_answers(); // so they went away
    let_go(&log, "gone");
    until_logged(&log, "ask gone");
    // Nobody looks at this app, so the answer to what they typed first called too.
    let calls = ["Done", "Needs you: tea?"].map(|said| format!("{}|bash · {first} · box||{said}", far(1, 1)));
    other.until_called("it needs them", &[&calls[0], &calls[1]]);
    assert_eq!(near.called(), [""; 0], "nobody typed here");
    let shown = other.tabs();
    other.press("18 1", "command");
    other.press("38 j", "command");
    let there = Some(far(1, 1));
    far::until("a key goes there, on another machine", || other.shown() == there, || format!("{:?}", other.shown()));
    assert_eq!(other.tabs(), shown, "in the tab that it had");
}

/// Both here and on another machine. The Enter of the user is long done with by then.
#[test]
fn what_an_agent_brings_of_another_one_calls() {
    let (mut near, _machines) = App::with_machines("brings", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    let there = near.begin_agent_by(|app, line| app.run(&["type", "-t", "%1", "--enter", "--no-wait", line]));
    let mut app = near.beside("bringer");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("the other opens", &[&own], 1);
    app.until_the_shell_answers();
    app.say("focus"); // or they never saw what it did on their Enter
    let here = app.begin_agent();
    app.say("text go now");
    until_logged(&here, "go now");
    thread::sleep(SETTLED);
    app.open_tab();
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("it goes there", &[&own, &format!("{own}-2"), &App::there(1, &first)]);
    app.type_there(&there);
    app.press("19 2", "command");
    app.until_the_shell_answers(); // so they are at neither
    // Each ends its turn, which calls, and then the question that it left open does.
    let place = [format!("1|bash · {own}"), format!("{}|bash · {first} · box", far(1, 1))];
    let said = ["Done", "Another agent waits for an answer: tea?"];
    let calls: Vec<_> = place.iter().flat_map(|place| said.map(|said| format!("{place}||{said}"))).collect();
    for (one, log, calls) in [(&app, &here, &calls[..2]), (&near, &there, &calls[..])] {
        let worker = log.with_extension("worker");
        let agent = one.folder.join("agent");
        one.run(&["new", "-d", "-s", "work", "/bin/sh", agent.to_str().unwrap(), worker.to_str().unwrap()]);
        far::until("it's there", || worker.exists(), String::new);
        one.run(&["type", "-t", "%1", "--enter", "--no-wait", "give now"]);
        until_logged(log, "give now");
        app.until_called("nobody else can answer", &calls.iter().map(|call| &**call).collect::<Vec<_>>());
    }
    assert_eq!(near.called(), [""; 0], "nobody typed there");
}

/// The machine comes last, after the number, as in the panel, since `-t` takes what is before it.
#[test]
fn a_window_with_a_name_there_is_called_by_its_address() {
    let (mut app, machines) = App::with_machines("address", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_panes("a tab there", &[1, far(1, 1)]);
    app.place();
    app.type_in("new -d -s garden");
    app.type_in("neww -d -t garden");
    far::until("two more", || machines[0].numbers() == [1, 2, 3], || format!("{:?}", machines[0].numbers()));
    app.type_in("attach -t garden:2");
    app.until_panes("in that one", &[1, far(1, 3)]);
    app.place();
    app.say("text sleep 1; printf '\\033]777;notify;Oven;Ready\\a'");
    app.press("18 1", "command");
    // The program comes after that, and may be another one by then.
    let call = format!("{}|Oven|garden:2 · box · ", far(1, 3));
    let is_so = || app.called().iter().any(|called| called.starts_with(&call));
    far::until("a program there", is_so, || format!("{:?}", app.called()));
    app.place();
    let printed = app.folder.join("printed");
    let machines = app.folder.join("far");
    app.say(&format!(
        "text FAR={0} PATH={0}/bin:$PATH {SOFYA} --host box capture-pane -p -t garden:2 > {1} 2>&1",
        machines.display(),
        printed.display()
    ));
    let printed = || fs::read_to_string(&printed).unwrap_or_default();
    far::until("the same window", || printed().contains("notify;Oven"), printed);
}
