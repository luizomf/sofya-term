//! An app that a browser brought, and that nobody moved with the Finder: macOS runs a copy of it from another place each time.

use super::*;

#[test]
fn a_copy_that_macos_runs_from_a_passing_place_opens_nothing_and_says_where_it_goes() {
    let folder = PathBuf::from("/tmp").join(format!("sofya-passing-{}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let place = folder.join("AppTranslocation/0A1B-2C3D/d");
    install_app(&place);
    fs::write(folder.join("stays"), "").unwrap(); // as the Finder opens it: see hide.m
    let mut sofya = App::prepared(&place.join(INSTALLED), &folder);
    let mut sofya = sofya_kernel::start(sofya.stderr(Stdio::null())).unwrap(); // where nobody reads
    let end = Instant::now() + PATIENCE;
    let code = loop {
        let code = sofya.try_wait().unwrap();
        if code.is_some() || Instant::now() > end {
            break code;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let _ = sofya.kill();
    let _ = sofya.wait();
    let boxes = || fs::read_to_string(folder.join("boxes")).unwrap_or_default();
    far::until("it's said in a box", || boxes().contains("drag Sofya to Applications"), boxes);
    let mut left: Vec<_> = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name()).collect();
    left.sort();
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(code.and_then(|code| code.code()), Some(1), "it opened");
    assert_eq!(left, ["AppTranslocation", "boxes", "stays"], "no list, no window and no shell");
}
