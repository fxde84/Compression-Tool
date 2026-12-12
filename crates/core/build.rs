use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=FX_PYTHON");
    for path in [
        "tools/version.py",
        "Cargo.toml",
        "Cargo.lock",
        "crates/core/Cargo.toml",
        "apps/cli/Cargo.toml",
        "apps/mcp/Cargo.toml",
        "apps/desktop/src-tauri/Cargo.toml",
        "apps/desktop/src-tauri/tauri.conf.json",
        "apps/desktop/package.json",
        "apps/desktop/package-lock.json",
    ] {
        println!("cargo:rerun-if-changed=../../{path}");
    }
    let python = std::env::var_os("FX_PYTHON")
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
    let status = Command::new(python)
        .args(["../../tools/version.py", "--cargo"])
        .status()
        .expect("Python 3.11+ is required for build versioning (FX_PYTHON)");
    assert!(status.success(), "Cannot determine build version");
}
