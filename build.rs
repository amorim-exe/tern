//! Windows only: embeds assets/icon.ico and version info (from Cargo.toml) into myterm.exe.
//! GNU targets (llvm-mingw) use llvm-windres; MSVC targets use llvm-rc (or rc.exe).
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_tool(names: &[&str], extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in extra_dirs {
        for n in names {
            let p = dir.join(n);
            if p.exists() {
                return Some(p);
            }
        }
    }
    // Fall back to PATH: pick the first name that runs.
    names
        .iter()
        .find(|n| Command::new(n).arg("--version").output().is_ok() || Command::new(n).arg("/?").output().is_ok())
        .map(PathBuf::from)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let out_dir = PathBuf::from(env("OUT_DIR"));
    let icon = Path::new(&env("CARGO_MANIFEST_DIR")).join("assets").join("icon.ico");
    let (maj, min, pat) = (env("CARGO_PKG_VERSION_MAJOR"), env("CARGO_PKG_VERSION_MINOR"), env("CARGO_PKG_VERSION_PATCH"));
    let ver = env("CARGO_PKG_VERSION");

    let rc = format!(
        r#"1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "amorim-exe"
      VALUE "FileDescription", "myterm"
      VALUE "ProductName", "myterm"
      VALUE "FileVersion", "{ver}"
      VALUE "ProductVersion", "{ver}"
      VALUE "OriginalFilename", "myterm.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    let rc_path = out_dir.join("myterm.rc");
    std::fs::write(&rc_path, rc).expect("write myterm.rc");

    if env("CARGO_CFG_TARGET_ENV") == "msvc" {
        let llvm = PathBuf::from(r"C:\Program Files\LLVM\bin");
        let tool = find_tool(&["llvm-rc.exe", "llvm-rc", "rc.exe"], &[llvm]).expect("need llvm-rc or rc.exe (install LLVM or the Windows SDK)");
        let res = out_dir.join("myterm.res");
        let status = Command::new(&tool)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res)
            .arg(&rc_path)
            .status()
            .unwrap_or_else(|e| panic!("running {}: {e}", tool.display()));
        assert!(status.success(), "resource compiler failed");
        // link.exe accepts compiled .res files as inputs.
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        // windres lives next to the llvm-mingw linker; fall back to PATH.
        let linker_dir: Vec<PathBuf> = std::env::var_os("RUSTC_LINKER")
            .map(PathBuf::from)
            .and_then(|l| l.parent().map(Path::to_path_buf))
            .into_iter()
            .collect();
        let tool = find_tool(&["llvm-windres.exe", "llvm-windres", "x86_64-w64-mingw32-windres", "windres"], &linker_dir).expect("need llvm-windres");
        let obj = out_dir.join("myterm_res.o");
        let status = Command::new(&tool)
            .args(["--target", "pe-x86-64", "-i"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj)
            .status()
            .unwrap_or_else(|e| panic!("running {}: {e}", tool.display()));
        assert!(status.success(), "windres failed");
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    }
}
