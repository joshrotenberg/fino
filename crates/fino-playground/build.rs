use std::{env, fs, path::Path};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../fino/native");
    // Applies at the final emcc link.
    for arg in [
        "-sMODULARIZE=1",
        "-sEXPORT_ES6=1",
        "-sEXPORT_NAME=createFino",
        "-sENVIRONMENT=web,worker,node",
        "-sALLOW_MEMORY_GROWTH=1",
        "-sSTACK_SIZE=8388608",
        "-sEXPORTED_FUNCTIONS=_main,_fino_run,_fino_free,_malloc,_free",
        "-sEXPORTED_RUNTIME_METHODS=stringToNewUTF8,UTF8ToString",
        "-sEXIT_RUNTIME=0",
        "-Oz",
    ] {
        println!("cargo::rustc-link-arg-bins={arg}");
    }
    if env::var_os("CARGO_FEATURE_CHECK").is_none() {
        return;
    }
    println!("cargo::rustc-link-arg-bins=-sEXPORTED_FUNCTIONS=_main,_fino_run,_fino_check,_fino_free,_malloc,_free");
    let upstream = Path::new("../../vendor/luau-analysis");
    println!("cargo::rerun-if-changed={}", upstream.display());
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        .opt_level_str("s")
        .debug(false)
        .define("LUA_API", "extern \"C\"")
        .define("LUACODE_API", "extern \"C\"")
        .define("LUA_VECTOR_SIZE", "3")
        .define("LUAI_MAXCSTACK", "1000000")
        .define("FINO_ANALYSIS_SHARED_PARSE_ERRORS", None)
        .flag("-include")
        .flag("../fino/native/analysis_flags.h")
        // The same two flags luau0-src passes for emscripten.
        .flag("-fexceptions")
        .flag("-fwasm-exceptions")
        .file("../fino/native/analyze.cpp")
        .file(upstream.join("Ast/src/Parser.cpp"));
    if cfg!(debug_assertions) {
        build.define("LUAU_ENABLE_ASSERT", None);
    }
    for library in [
        "Analysis", "Ast", "Bytecode", "Common", "Compiler", "Config", "VM", "Require",
    ] {
        build.include(upstream.join(library).join("include"));
    }
    let mut sources = fs::read_dir(upstream.join("Analysis/src"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cpp"))
        .collect::<Vec<_>>();
    sources.sort();
    build.files(sources).compile("fino_luau_analysis");
}
