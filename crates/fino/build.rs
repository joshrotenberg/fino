use std::env;

use sha2::{Digest, Sha256};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../../Cargo.lock");
    // The prebuilt runner on disk may be replaced while a builder is running.
    // Check the producing compiler and target before handing bytecode to Luau.
    let mut abi = Sha256::new();
    abi.update(b"Fino Luau bytecode ABI v1\0");
    abi.update(env::var("TARGET").unwrap().as_bytes());
    abi.update(b"\0");
    abi.update(include_bytes!("../../Cargo.lock"));
    println!("cargo::rustc-env=FINO_BYTECODE_ABI={:x}", abi.finalize());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64")
    {
        // `fino build` inserts one Mach-O segment command and section header.
        println!("cargo::rustc-link-arg-bin=fino=-Wl,-headerpad,1000");
    }
}
