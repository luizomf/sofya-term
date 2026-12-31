//! What changes when a program asks for more files, and for whom. This test has a file of its own, since the limit is
//! for the whole process.

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use sofya_panes::files;

#[test]
fn a_program_has_more_and_those_that_start_as_before_have_what_there_was() {
    let limit = getrlimit(Resource::Nofile);
    let now = || getrlimit(Resource::Nofile);
    setrlimit(Resource::Nofile, Rlimit { current: Some(200), ..limit }).unwrap();
    assert_eq!((files::before(), files::as_before(|| now().current)), (None, Some(200)), "nobody asked yet");

    files::ask_for_more();
    let most = limit.maximum.map_or(10240, |maximum| maximum.min(10240));
    assert_eq!(now(), Rlimit { current: Some(most), ..limit });
    let shell = || {
        let said = sofya_kernel::output(std::process::Command::new("/bin/sh").args(["-c", "ulimit -Sn"])).unwrap();
        String::from_utf8(said.stdout).unwrap().trim().parse::<u64>().unwrap()
    };
    assert_eq!([files::as_before(shell), shell()], [200, most]);
    assert_eq!(now(), Rlimit { current: Some(most), ..limit }, "and back");

    files::ask_for_more();
    assert_eq!(files::before(), Some(200), "what there was before the first time");
}
