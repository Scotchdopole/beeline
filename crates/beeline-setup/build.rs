//! Embeds the Beeline program the installer installs. `scripts/package.ps1` sets
//! `BEELINE_PAYLOAD` to the release `beeline.exe`; without it (ordinary workspace
//! builds) the installer is built empty and says so when started. Also adds the icon.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=BEELINE_PAYLOAD");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("payload.bin");
    let bytes = match std::env::var_os("BEELINE_PAYLOAD") {
        Some(path) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&path).display());
            std::fs::read(&path).unwrap_or_else(|error| panic!("BEELINE_PAYLOAD {}: {error}", PathBuf::from(&path).display()))
        }
        None => Vec::new(),
    };
    if let Err(error) = std::fs::write(&out, bytes) {
        panic!("can't write {}: {error}", out.display());
    }
    println!("cargo:rerun-if-changed=../../assets/logo/beeline.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("../../assets/logo/beeline.ico").set("ProductName", "Beeline").set("FileDescription", "Beeline setup");
    if let Err(error) = resource.compile() {
        panic!("adding the icon failed: {error}");
    }
}
