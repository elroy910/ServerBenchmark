use sha2::{Digest, Sha256};
fn main() {
    let compiler = std::process::Command::new(std::env::var("RUSTC").unwrap())
        .arg("--version")
        .output()
        .unwrap();
    let compiler = String::from_utf8(compiler.stdout).unwrap();
    let manifest = std::fs::read_to_string("../../Cargo.toml").unwrap();
    let profile = manifest
        .split("[profile.release]")
        .nth(1)
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let approved = std::env::var("PROFILE").as_deref() == Ok("release")
        && std::env::var("OPT_LEVEL").as_deref() == Ok("3")
        && std::env::var("CARGO_ENCODED_RUSTFLAGS")
            .unwrap_or_default()
            .is_empty()
        && !std::env::vars().any(|(key, _)| key.starts_with("CARGO_PROFILE_RELEASE_"))
        && profile == "codegen-units = 1\nlto = \"thin\"\npanic = \"unwind\"";
    println!("cargo:rustc-env=PREVIEW_COMPILER={}", compiler.trim());
    println!(
        "cargo:rustc-env=PREVIEW_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!("cargo:rustc-env=PREVIEW_APPROVED={}", u8::from(approved));
    println!(
        "cargo:rustc-env=PREVIEW_LOCK_SHA256={:x}",
        Sha256::digest(std::fs::read("../../Cargo.lock").unwrap())
    );
    for path in ["build.rs", "../../Cargo.toml", "../../Cargo.lock"] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    // Explicit overrides are conservatively disallowed for this distributed policy.
    for key in [
        "OPT_LEVEL",
        "LTO",
        "CODEGEN_UNITS",
        "PANIC",
        "DEBUG",
        "STRIP",
        "OVERFLOW_CHECKS",
        "DEBUG_ASSERTIONS",
        "INCREMENTAL",
    ] {
        println!("cargo:rerun-if-env-changed=CARGO_PROFILE_RELEASE_{key}");
    }
}
