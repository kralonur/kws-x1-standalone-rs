use std::{env, fs, path::PathBuf};

/// Each binary's memory layout, which cortex-m-rt's `link.x` includes as
/// `memory.x` from the linker search path.
const LAYOUTS: [(&str, &str); 2] = [("firmware", "memory.x"), ("unpacker", "unpacker.x")];
/// The unpacker's layout with the `usb-install` feature.
const USB_UNPACKER: &str = "unpacker-usb.x";

fn main() -> std::io::Result<()> {
    // Cargo supplies OUT_DIR for build scripts.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo must provide OUT_DIR"));
    let usb = env::var_os("CARGO_FEATURE_USB_INSTALL").is_some();
    for (bin, layout) in LAYOUTS {
        let layout = if usb && bin == "unpacker" {
            USB_UNPACKER
        } else {
            layout
        };
        let dir = out.join(bin);
        fs::create_dir_all(&dir)?;
        fs::copy(layout, dir.join("memory.x"))?;
        println!("cargo:rustc-link-arg-bin={bin}=-L{}", dir.display());
        println!("cargo:rerun-if-changed={layout}");
    }
    // Marker consumed by memory.x and firmware-pack; not a flash payload.
    println!("cargo:rustc-link-arg-bins=--defsym=__logger_image=1");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    // Keep one of each identical functions, which frees over 1 KB. The linker does this
    // only within an output section, so nothing moves from main to upper flash.
    println!("cargo:rustc-link-arg-bin=firmware=--icf=all");
    // Cluster similar sections within each flash region so their matches
    // stay in the compressor's 64 KiB dictionary. Leave RAM order alone.
    println!("cargo:rustc-link-arg-bin=firmware=--bp-compression-sort-section=.text.*");
    println!("cargo:rustc-link-arg-bin=firmware=--bp-compression-sort-section=.rodata.*");
    println!("cargo:rerun-if-changed=build.rs");
    Ok(())
}
