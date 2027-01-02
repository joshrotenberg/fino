//! Sets how `emcc` links the module. Other targets need nothing.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten") {
        return;
    }
    for argument in [
        "-Oz",
        "-sMODULARIZE=1",
        "-sEXPORT_ES6=1",
        "-sEXPORT_NAME=createFino",
        "-sENVIRONMENT=web,worker,node",
        "-sEXIT_RUNTIME=0",
        "-sALLOW_MEMORY_GROWTH=1",
        // A script gets 256 MiB. The type checker has no limit of its own.
        "-sMAXIMUM_MEMORY=536870912",
        // The type checker and nested Luau calls need as much as on Linux.
        "-sSTACK_SIZE=8388608",
        "-sFORCE_FILESYSTEM=1",
        "-sEXPORTED_FUNCTIONS=_main,_fino_run,_malloc,_free",
        "-sEXPORTED_RUNTIME_METHODS=FS,stringToNewUTF8",
    ] {
        println!("cargo::rustc-link-arg-bins={argument}");
    }
}
