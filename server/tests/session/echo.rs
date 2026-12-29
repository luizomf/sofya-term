//! What a program hears back never has words of its own choosing in it. An answer goes in as if it were typed: one with a text
//! that the program picked would have the shell after it, or the one before an ssh, run that text.

use super::*;

/// No answer may have this.
const MARK: &str = "zQz";

#[test]
fn no_answer_has_what_the_program_said() {
    // The title, and then each way of asking for something back that a terminal has had: the title and the name of the icon,
    // who is there, a setting and a capability by a name that isn't one, the clipboard, a color, and a picture that isn't one.
    let asks = [
        r"\033]0;zQztitle\007\033]1;zQzicon\007\033]2;zQzwindow\007",
        r"\033[21t\033[20t\033[>0;zQzt\033[#S",
        r"\005",
        r"\033P$qzQz\033\\\033P+qzQz\033\\\033P+q7a517a\033\\",
        r"\033]52;c;?\007\033]52;c;elF6\007\033]52;c;?\007",
        r"\033]4;1;?\007\033]4;zQz;?\007\033]10;?\007\033]21;zQz=?\033\\\033]7;zQz\007\033]9;zQz\007",
        r"\033_Gi=31,a=q,f=100,t=f;elF6\033\\\033_Gi=1,a=zQz;AAAA\033\\",
        r"\033[6n\033[?6n\033[5n\033[c\033[>c\033[=c\033[>q\033[?u\033[?2026$p\033[14t\033[18t",
        r"\033]66;zQz\007\033]99;i=zQz;zQz\033\\\033]133;A;aid=zQz\007\033]1337;zQz\007\033]7501;state=clear:id=zQz\007",
    ];
    // What comes back within a second of the last of it, as it is but for the codes that would move something here.
    let script = format!(
        "stty raw -echo min 0 time 10; printf '{}'; printf 'heard['; cat | tr '\\033\\007\\234' 'EBS'; printf ']end'; sleep 60",
        asks.concat().replace('\'', "")
    );
    let server = Server::start("echo", &sh(&script));
    let mut window = server.window();
    // It also hears what the program has to say to its user, which goes to nobody's keyboard.
    let end = Instant::now() + PATIENCE;
    while !window.frame.text().contains("]end") {
        assert!(Instant::now() < end, "it never ended: {}", window.frame.text());
        if let Some(Reply::Screen(screen)) = window.hear() {
            window.frame.apply(*screen);
        }
    }
    let text = window.frame.text().replace('\n', "");
    let heard = text.split_once("heard[").and_then(|(_, heard)| heard.rsplit_once("]end")).unwrap().0;
    assert!(heard.contains("E[?62;"), "it heard the answers: {heard}");
    assert!(!heard.contains(MARK) && !heard.contains("7a517a") && !heard.contains("elF6"), "{heard}");
}
