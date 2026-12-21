// Keep CPU builds and cross compilation independent of the Apple SDK. The
// macOS build embeds a small helper instead of requiring a runtime compiler.
use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rustc-check-cfg=cfg(pcb_metal)");
    println!("cargo:rerun-if-changed=metal/compute.m");
    println!("cargo:rerun-if-changed=metal/compute.metal");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
        || env::var("HOST") != env::var("TARGET")
    {
        return;
    }
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pcb-metal");
    let compiled = Command::new("xcrun")
        .args([
            "clang",
            "-O2",
            "-fobjc-arc",
            "-framework",
            "Foundation",
            "-framework",
            "Metal",
            "metal/compute.m",
            "-o",
        ])
        .arg(&dest)
        .status();
    if compiled.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-cfg=pcb_metal");
    } else {
        println!("cargo:warning=Metal helper unavailable, CPU backend remains available");
    }
}
