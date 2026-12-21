use std::env;
use std::path::PathBuf;
use std::process::{self, Command};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(midistage_winmm_dll_only)");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let src_dir = manifest_dir.join("src");
    for file in [
        "lib.rs",
        "protocol.rs",
        "registry_setup.rs",
        "win32_ffi.rs",
        "winmm_exports.rs",
    ] {
        println!("cargo:rerun-if-changed={}", src_dir.join(file).display());
    }

    // Only build the embedded Windows WinMM user-mode DLL when targeting Windows.
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let dll_out = out_dir.join("midistage_winmm.dll");
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let target = env::var("TARGET").unwrap_or_default();

    let mut cmd = Command::new(rustc);
    cmd.arg("--edition=2021")
        .arg("--crate-name")
        .arg("midistage_winmm")
        .arg("--crate-type")
        .arg("cdylib")
        .arg("--cfg")
        .arg("midistage_winmm_dll_only")
        .arg("-C")
        .arg("opt-level=s")
        .arg("-C")
        .arg("panic=abort")
        .arg("-C")
        .arg("strip=symbols");

    if !target.is_empty() {
        cmd.arg("--target").arg(&target);
    }

    cmd.arg("-o").arg(&dll_out).arg(src_dir.join("lib.rs"));

    match cmd.output() {
        Ok(res) if res.status.success() => {}
        Ok(res) => {
            let stderr = String::from_utf8_lossy(&res.stderr);
            eprintln!("failed to compile embedded midistage_winmm.dll:\n{stderr}");
            process::exit(1);
        }
        Err(err) => {
            eprintln!("failed to invoke rustc for embedded midistage_winmm.dll: {err}");
            process::exit(1);
        }
    }
}
