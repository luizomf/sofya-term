//! What the app adds to `sofya --version --verbose`: the GPU that it would draw with, which only it can ask.

use std::{
    io::{self, Write as _},
    process::Command,
};

use sofya_cli::report;
use sofya_panes::own_program;

use crate::{painter, system};

/// How this program asks itself for the GPU.
pub const GPU: &str = "--gpu-of-report";

pub fn print() -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(report().as_bytes())?;
    writeln!(out, "gpu: {}", asked_apart().unwrap_or_else(|| "couldn't ask".into()))
}

/// A driver and its loader write what they like where errors go, paths of your home included, and may crash. So another
/// process asks it, and only its answer is kept.
fn asked_apart() -> Option<String> {
    let mut command = Command::new(own_program().ok()?);
    let said = sofya_kernel::output(command.arg(GPU)).ok()?;
    let said = String::from_utf8_lossy(&said.stdout);
    said.lines().find_map(|line| line.strip_prefix("gpu: ")).map(str::to_owned)
}

pub fn gpu() -> String {
    let Ok(adapter) = painter::adapter(&system::instance()) else { return "none found".into() };
    let info = adapter.get_info();
    described(&info.name, &format!("{:?}", info.backend), &format!("{} {}", info.driver, info.driver_info))
}

/// A driver writes its own names, so they keep only what such a name is made of: never a path.
fn described(name: &str, backend: &str, driver: &str) -> String {
    let clean = |text: &str| {
        let of_a_name = |letter: &char| letter.is_ascii_alphanumeric() || " .-_(),+:".contains(*letter);
        text.chars().filter(of_a_name).take(80).collect::<String>().trim().to_owned()
    };
    let driver = clean(driver);
    let driver = if driver.is_empty() { driver } else { format!(", {driver}") };
    format!("{} ({}{driver})", clean(name), clean(backend))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_is_described_with_no_path() {
        assert_eq!(described("Apple M4", "Metal", " "), "Apple M4 (Metal)");
        let mesa = described("llvmpipe (LLVM 20.1.8, 128 bits)", "Vulkan", "llvmpipe Mesa 25.1.9 (LLVM 20.1.8)");
        assert_eq!(mesa, "llvmpipe (LLVM 20.1.8, 128 bits) (Vulkan, llvmpipe Mesa 25.1.9 (LLVM 20.1.8))");
        assert_eq!(described("GPU\n~/x", "Gl", "/usr/lib/x.so\u{1b}"), "GPUx (Gl, usrlibx.so)");
    }
}
