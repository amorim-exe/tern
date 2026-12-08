//! Embeds assets/icon.ico + version info into myterm.exe (Windows only).
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/myterm.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // windres lives next to the llvm-mingw linker; fall back to PATH.
    let windres = std::env::var_os("RUSTC_LINKER")
        .map(PathBuf::from)
        .and_then(|l| l.parent().map(|d| d.join("llvm-windres.exe")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("llvm-windres"));

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("myterm_res.o");
    let status = Command::new(&windres)
        .current_dir(Path::new("assets"))
        .args(["--target", "pe-x86-64", "-i", "myterm.rc", "-o"])
        .arg(&out)
        .status()
        .unwrap_or_else(|e| panic!("running {}: {e}", windres.display()));
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
