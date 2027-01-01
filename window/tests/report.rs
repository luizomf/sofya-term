//! `sofya --version --verbose` of the app, which also asks a driver for the GPU.

use std::{
    fs,
    os::unix::fs::DirBuilderExt as _,
    path::PathBuf,
    process::{self, Command, Stdio},
};

#[test]
fn the_report_of_the_app_has_its_gpu_and_nothing_else_from_a_driver() {
    let home = PathBuf::from("/tmp").join(format!("sofya-gpu-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let say = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya"));
        command.args(arguments).env("SOFYA_STATE_DIR", &home).env("HOME", &home).env_remove("SSH_CONNECTION");
        command.env("VK_LOADER_DEBUG", "all"); // on Linux the loader then says much, with paths
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = sofya_kernel::output(&mut command).unwrap();
        assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(say(&["help", "type"]).starts_with("sofya type -t WINDOW"), "the app has no such option");
    let (version, said) = (say(&["--version"]), say(&["--version", "--verbose"]));
    fs::remove_dir_all(&home).unwrap();
    assert!(said.starts_with(&version), "{said}");
    let gpu = said.lines().last().unwrap();
    assert!(gpu.starts_with("gpu: ") && gpu != "gpu: couldn't ask", "{said}");
    assert!(!said.contains('/') && !said.contains("sofya-gpu"), "a path:\n{said}");
}
