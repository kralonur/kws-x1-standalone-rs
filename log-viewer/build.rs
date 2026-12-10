use std::fs;
use std::path::Path;

fn main() {
    let manifest = Path::new("../firmware/Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let contents = fs::read_to_string(manifest)
        .expect("log-viewer/build.rs requires ../firmware/Cargo.toml to read firmware version");
    let version =
        package_version(&contents).expect("missing [package] version in ../firmware/Cargo.toml");
    println!("cargo:rustc-env=FIRMWARE_VERSION={version}");
}

fn package_version(toml: &str) -> Option<&str> {
    let mut in_package = false;
    for line in toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("version") {
            let rest = rest.trim_start().strip_prefix('=')?.trim();
            return rest.strip_prefix('"')?.strip_suffix('"');
        }
    }
    None
}
