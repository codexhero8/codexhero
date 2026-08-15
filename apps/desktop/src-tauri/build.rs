#[path = "src/sha256.rs"]
mod sha256;

use std::{env, fs, path::PathBuf};

fn main() {
    let target = env::var("TARGET").expect("Cargo TARGET is available");
    let extension = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    let sidecar =
        PathBuf::from("binaries").join(format!("codexhero-auth-helper-{target}{extension}"));
    println!("cargo:rerun-if-changed={}", sidecar.display());
    let expected = fs::read(&sidecar)
        .map(|bytes| sha256::digest_hex(&bytes))
        .unwrap_or_else(|_| "UNAVAILABLE".to_string());
    println!("cargo:rustc-env=CODEXHERO_HELPER_SHA256={expected}");
    tauri_build::build()
}
