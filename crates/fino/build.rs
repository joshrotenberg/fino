use std::{
    env, fs,
    path::{Path, PathBuf},
};

// This build dependency pins the Luau source shared with mlua-sys.
use luau0_src as _;
use sha2::{Digest, Sha256};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../../Cargo.lock");
    build_conditionals();
    build_analyzer();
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

fn build_conditionals() {
    println!("cargo::rerun-if-changed=src/compiler/conditionals.luau");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let bytecode = mlua::chunk::Compiler::new()
        .compile(include_str!("src/compiler/conditionals.luau"))
        .expect("compile the generated conditional transformers");
    fs::write(out.join("conditionals.luauc"), bytecode)
        .expect("write the embedded conditional transformers");
}

fn build_analyzer() {
    let luau_versions = include_str!("../../Cargo.lock")
        .split("[[package]]")
        .filter(|package| package.lines().any(|line| line == "name = \"luau0-src\""))
        .map(|package| package.lines().find(|line| line.starts_with("version = ")));
    assert!(
        luau_versions.eq([Some("version = \"0.24.1+luau748\"")]),
        "update vendor/luau-analysis to match luau0-src in Cargo.lock"
    );
    let upstream = Path::new("../../vendor/luau-analysis");
    println!("cargo::rerun-if-changed={}", upstream.display());
    println!("cargo::rerun-if-changed=native");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        .opt_level(2)
        .debug(false)
        .define("LUA_API", "extern \"C\"")
        .define("LUACODE_API", "extern \"C\"")
        .define("LUA_VECTOR_SIZE", "3")
        .define("LUAI_MAXCSTACK", "1000000")
        .define("FINO_ANALYSIS_SHARED_PARSE_ERRORS", None)
        .file("native/analyze.cpp")
        .file(upstream.join("Ast/src/Parser.cpp"));
    let flags =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("native/analysis_flags.h");
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc").flag(format!("/FI{}", flags.display()));
    } else {
        build.flag("-include").flag(flags.as_os_str());
    }
    // luau0-src uses its Cargo build unit's assertion setting as well.
    if cfg!(debug_assertions) {
        build.define("LUAU_ENABLE_ASSERT", None);
    }
    println!("cargo::rerun-if-env-changed=LUAU_CXXFLAGS");
    if let Ok(flags) = env::var("LUAU_CXXFLAGS") {
        for flag in flags.split_whitespace() {
            build.flag(flag);
        }
    }
    for library in [
        "Analysis", "Ast", "Bytecode", "Common", "Compiler", "Config", "VM", "Require",
    ] {
        build.include(upstream.join(library).join("include"));
    }
    println!("cargo::rerun-if-env-changed=LUAU_INCLUDE_DIRS");
    if let Some(dirs) = env::var_os("LUAU_INCLUDE_DIRS") {
        build.includes(env::split_paths(&dirs));
    }
    let mut sources = fs::read_dir(upstream.join("Analysis/src"))
        .expect("vendored Luau Analysis sources")
        .map(|entry| entry.expect("Luau Analysis source entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cpp"))
        .collect::<Vec<_>>();
    sources.sort();
    build.files(sources).compile("fino_luau_analysis");
}
