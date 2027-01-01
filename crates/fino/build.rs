use std::{
    env, fs,
    path::{Path, PathBuf},
};

// This build dependency pins the Luau source shared with mlua-sys.
use luau0_src as _;
use sha2::{Digest, Sha256};

#[path = "src/stdlib/compiler.rs"]
mod compiler;

#[path = "src/taro/compiler.rs"]
#[allow(dead_code, reason = "the library reads the maps that this writes")]
mod taro;

/// Files that a checkout keeps outside this crate.
struct Outside {
    lock: PathBuf,
    analyzer: PathBuf,
    reference: PathBuf,
    taro: PathBuf,
}

impl Outside {
    /// The links in `package` put these files into the crate that Cargo
    /// publishes. A checkout uses the originals, because Git on Windows can
    /// write a link as a text file.
    fn find() -> Self {
        let checkout = Path::new("../..");
        if checkout.join("vendor/luau-analysis").is_dir() {
            Self {
                lock: checkout.join("Cargo.lock"),
                analyzer: checkout.join("vendor/luau-analysis"),
                reference: checkout.join("docs/reference"),
                taro: checkout.join("vendor/taro"),
            }
        } else {
            Self {
                lock: "Cargo.lock".into(),
                analyzer: "package/luau-analysis".into(),
                reference: "package/reference".into(),
                taro: "package/taro".into(),
            }
        }
    }
}

fn main() {
    let outside = Outside::find();
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={}", outside.lock.display());
    // `src/cli_doc.rs` includes the pages, with a path that starts at `src`.
    println!(
        "cargo::rustc-env=FINO_REFERENCE=../{}",
        outside.reference.display()
    );
    let lock = fs::read_to_string(&outside.lock).expect("read Cargo.lock");
    build_analyzer(&outside.analyzer, &lock);
    compile_standard_modules();
    compile_taro_libraries(&outside.taro);
    // The prebuilt runner on disk may be replaced while a builder is running.
    // Check the producing compiler and target before handing bytecode to Luau.
    let mut abi = Sha256::new();
    abi.update(b"Fino Luau bytecode ABI v1\0");
    abi.update(env::var("TARGET").unwrap().as_bytes());
    abi.update(b"\0");
    abi.update(lock.as_bytes());
    println!("cargo::rustc-env=FINO_BYTECODE_ABI={:x}", abi.finalize());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64")
    {
        // `fino build` inserts one Mach-O segment command and section header.
        println!("cargo::rustc-link-arg-bin=fino=-Wl,-headerpad,1000");
    }
    // `fino build` and the REPL parse on the main thread, and the parser
    // recurses with the source. Windows gives that thread 1 MiB, which a debug
    // build can exceed on an ordinary script. Reserve the 8 MiB that Linux and
    // macOS give it. `fino check` has a thread of its own.
    let env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    match (env::var("CARGO_CFG_TARGET_OS").as_deref(), env.as_str()) {
        (Ok("windows"), "msvc") => {
            println!("cargo::rustc-link-arg-bin=fino=/STACK:8388608");
        }
        (Ok("windows"), "gnu") => {
            println!("cargo::rustc-link-arg-bin=fino=-Wl,--stack,8388608");
        }
        _ => {}
    }
    link_runner();
}

/// Shapes the link of the `fino` binary so that the process starts sooner.
///
/// Tests, examples and embedders keep the platform's default link. Only
/// x86-64 GNU/Linux is covered, because that is where the effect was measured.
/// Set `FINO_DEFAULT_LINK` to `1` or `true` to leave the runner alone as well.
fn link_runner() {
    println!("cargo::rerun-if-env-changed=FINO_DEFAULT_LINK");
    let cfg = |name: &str| env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if (cfg("ARCH"), cfg("OS"), cfg("ENV")) != ("x86_64".into(), "linux".into(), "gnu".into())
        || matches!(env::var("FINO_DEFAULT_LINK").as_deref(), Ok("1" | "true"))
    {
        return;
    }
    // Loading libstdc++.so and libgcc_s.so and binding their symbols takes
    // about 0.5 ms of each start. The link line names both libraries after
    // every object, so a later static copy would lose to them. A directory
    // that holds only archives under those names comes first in the search
    // instead: the linker looks in `-L` directories before the system ones.
    let compiler = cc::Build::new()
        .cpp(true)
        .cargo_metadata(false)
        .get_compiler();
    let archive = |name: &str| {
        let output = compiler
            .to_command()
            .arg(format!("-print-file-name={name}"))
            .output()
            .ok()?;
        let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
        // A compiler without the archive echoes the bare name.
        (path.is_absolute() && path.is_file()).then_some(path)
    };
    if let (Some(cxx), Some(unwind)) = (archive("libstdc++.a"), archive("libgcc_eh.a")) {
        let runtimes = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("runner-runtimes");
        fs::create_dir_all(&runtimes).expect("runner runtime directory");
        for (archive, name) in [(cxx, "libstdc++.a"), (unwind, "libgcc_s.a")] {
            println!("cargo::rerun-if-changed={}", archive.display());
            fs::copy(&archive, runtimes.join(name)).expect("copy a runtime archive");
        }
        println!("cargo::rustc-link-arg-bin=fino=-L{}", runtimes.display());
    }
    // rust-lld, the default linker for this target, otherwise leaves the
    // hundred or so C++ static initializers scattered over the text, and each
    // one costs a page fault before `main`.
    let flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    if !["fuse-ld", "linker-features", "link-self-contained"]
        .iter()
        .any(|choice| flags.contains(choice))
    {
        println!("cargo::rustc-link-arg-bin=fino=-Wl,-z,keep-text-section-prefix");
    }
}

/// Compiles `stdlib/*.luau` to the bytecode that the runner loads in place of
/// the sources, and writes the table that `src/stdlib.rs` includes.
///
/// `build_analyzer` has checked that the lock file holds one Luau version, so
/// mlua here is the compiler that the VM links, and the `fino` command gives
/// its VMs the same options.
fn compile_standard_modules() {
    println!("cargo::rerun-if-changed=stdlib");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let bytecode = out.join("stdlib-bytecode");
    fs::create_dir_all(&bytecode).expect("standard module bytecode directory");
    let mut sources = fs::read_dir("stdlib")
        .expect("standard module sources")
        .map(|entry| entry.expect("standard module source entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "luau")
        })
        .collect::<Vec<_>>();
    sources.sort();
    // A target of the other byte order gets an empty table and compiles the
    // sources as it runs.
    if !same_byte_order() {
        sources.clear();
    }
    let compiler = compiler::standard_module_compiler();
    let mut table = String::from("&[\n");
    for source in sources {
        let name = source.file_name().unwrap().to_str().unwrap();
        let text = fs::read(&source).expect("standard module source");
        // The runner reports a source that does not compile when it loads it.
        let Ok(compiled) = compiler.compile(&text) else {
            println!("cargo::warning={name} does not compile; the runner will load its source");
            continue;
        };
        let file = bytecode.join(name).with_extension("luauc");
        fs::write(&file, compiled).expect("write standard module bytecode");
        table.push_str(&format!("    ({name:?}, include_bytes!({file:?})),\n"));
    }
    table.push(']');
    fs::write(out.join("stdlib_bytecode.rs"), table).expect("write the bytecode table");
}

/// Whether the target reads the bytecode that this machine writes. Luau writes
/// instructions and numbers in the byte order of the machine that compiles, and
/// reads them in the order of the one that runs. Nothing else in the format
/// depends on the machine.
fn same_byte_order() -> bool {
    let host = if cfg!(target_endian = "big") {
        "big"
    } else {
        "little"
    };
    env::var("CARGO_CFG_TARGET_ENDIAN").as_deref() == Ok(host)
}

fn compile_luau(source: &[u8]) -> Vec<u8> {
    let compiler = compiler::standard_module_compiler();
    compiler.compile(source).expect("compile Luau of Taro")
}

/// Writes the tables that `src/taro.rs` includes: the modules of the Taro
/// compiler, and the Luau of each library that fino ships for Taro files.
fn compile_taro_libraries(vendored: &Path) {
    println!("cargo::rerun-if-changed={}", vendored.display());
    println!("cargo::rerun-if-changed=taro");
    let vendored = vendored.canonicalize().expect("vendored Taro");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let generated = out.join("taro");
    fs::create_dir_all(&generated).expect("Taro output directory");

    let modules = taro::MODULES.map(|name| {
        let file = vendored.join("src").join(format!("{name}.luau"));
        fs::read(file).expect("Taro compiler module")
    });
    // As for the standard modules, a target of the other byte order gets the
    // sources.
    let (mode, loaded) = if same_byte_order() {
        let compiled = modules.each_ref().map(|source| compile_luau(source));
        ("Binary", compiled)
    } else {
        ("Text", modules.clone())
    };
    let mut table = String::new();
    for (name, code) in taro::MODULES.iter().zip(loaded) {
        let file = generated.join(name);
        fs::write(&file, code).expect("write a Taro compiler module");
        table.push_str(&format!("        include_bytes!({file:?}),\n"));
    }
    fs::write(
        out.join("taro_compiler.rs"),
        format!("(ChunkMode::{mode}, [\n{table}    ])"),
    )
    .expect("write the table of Taro compiler modules");
    let compiler = taro::Compiler::new(
        mlua::Lua::new(),
        mlua::chunk::ChunkMode::Text,
        modules.iter().map(Vec::as_slice),
    )
    .expect("load the Taro compiler");

    // `script` is fino's own. Taro's needs Lune to start programs.
    let here = env::current_dir().expect("package directory");
    let mut table = String::new();
    for name in ["core", "schema", "script", "task", "test"] {
        let file = if name == "script" {
            here.join("taro/script.taro")
        } else {
            vendored.join("lib").join(format!("{name}.taro"))
        };
        let source = fs::read_to_string(&file).expect("Taro library");
        let path = format!("@taro/{name}.taro");
        let library = compiler
            .compile(&path, &source, &[], |required, _| {
                Err(format!("a library cannot import the macros of {required}"))
            })
            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let luau = generated.join(format!("{name}.luau"));
        let map = generated.join(format!("{name}.map"));
        let bytecode = generated.join(format!("{name}.luauc"));
        let compiled = same_byte_order().then(|| compile_luau(library.luau.as_bytes()));
        fs::write(&bytecode, compiled.unwrap_or_default()).expect("write Taro library bytecode");
        fs::write(&luau, library.luau).expect("write the Luau of a Taro library");
        fs::write(&map, library.map.to_text()).expect("write the map of a Taro library");
        table.push_str(&format!(
            "    Library {{ spec: \"@taro/{name}\", path: {path:?}, source: include_str!({file:?}), \
             luau: include_str!({luau:?}), map: include_str!({map:?}), bytecode: include_bytes!({bytecode:?}) }},\n"
        ));
    }
    fs::write(out.join("taro_libraries.rs"), format!("[\n{table}]"))
        .expect("write the table of Taro libraries");
}

fn build_analyzer(upstream: &Path, lock: &str) {
    let luau_versions = lock
        .split("[[package]]")
        .filter(|package| package.lines().any(|line| line == "name = \"luau0-src\""))
        .map(|package| package.lines().find(|line| line.starts_with("version = ")));
    assert!(
        luau_versions.eq([Some("version = \"0.24.1+luau748\"")]),
        "update vendor/luau-analysis to match luau0-src in Cargo.lock"
    );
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
        // These read the VM's own structures. Its version is checked above.
        .include(upstream.join("VM/src"))
        .file("native/frame.cpp")
        .file("native/table.cpp")
        .file("native/lines.cpp")
        .file(upstream.join("Ast/src/Parser.cpp"));
    let flags =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("native/analysis_flags.h");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("emscripten") {
        // A web page loads this build, so prefer size. luau0-src compiles the
        // VM with the same two flags, and exceptions cross between the two.
        build
            .opt_level_str("s")
            .flag("-fexceptions")
            .flag("-fwasm-exceptions");
    }
    let compiler = build.get_compiler();
    if compiler.is_like_msvc() {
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
    build.files(sources);
    // This script also runs when a standard module changes, and the compile
    // takes minutes. An archive that an earlier run made from the same files
    // with the same commands is linked as it is.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let archive = out.join("libfino_luau_analysis.a");
    let stamp = out.join("fino_luau_analysis.stamp");
    // Only a compile makes `cc` ask Cargo to watch these.
    for name in COMPILER_ENVIRONMENT {
        println!("cargo::rerun-if-env-changed={name}");
    }
    let inputs = analyzer_inputs(&build, &[upstream, Path::new("native")]);
    if inputs.is_some() && archive.is_file() && fs::read_to_string(&stamp).ok() == inputs {
        cc::emit_link_directives(&build, &archive);
    } else {
        // A compile that stops halfway must not leave the stamp of the last one.
        let _ = fs::remove_file(&stamp);
        build.compile("fino_luau_analysis");
        if let Some(inputs) = inputs {
            fs::write(&stamp, inputs).expect("write the analyzer stamp");
        }
    }
    let target = env::var("TARGET");
    if target.as_deref() == Ok("aarch64-unknown-linux-musl")
        && env::var("HOST") == target
        && compiler.is_like_gnu()
    {
        // Luau's CodeAllocator needs libgcc's __clear_cache. Add libgcc at the
        // final link so it follows the dependency archive that references it.
        println!("cargo::rustc-link-arg=-lgcc");
    }
}

/// Variables that compilers read by themselves, so that they show in no command
/// line. Values that `cc` reads or passes on are in the commands already.
const COMPILER_ENVIRONMENT: [&str; 17] = [
    // GCC and Clang
    "CPATH",
    "CPLUS_INCLUDE_PATH",
    "COMPILER_PATH",
    "GCC_EXEC_PREFIX",
    "SOURCE_DATE_EPOCH",
    "CCC_OVERRIDE_OPTIONS",
    "CLANG_NO_DEFAULT_CONFIG",
    // Apple's compiler launcher
    "DEVELOPER_DIR",
    "TOOLCHAINS",
    "SDKROOT",
    "MACOSX_DEPLOYMENT_TARGET",
    // Visual C++, and Clang for its target
    "INCLUDE",
    "EXTERNAL_INCLUDE",
    "VCToolsInstallDir",
    "VCINSTALLDIR",
    "CL",
    "_CL_",
];

/// Identifies what the analyzer archive is made from: this script, the
/// commands that compile and archive, `COMPILER_ENVIRONMENT` and each file
/// under `trees`.
///
/// Returns `None` where headers from outside `trees` take part, because the
/// script does not know which of them the sources include.
fn analyzer_inputs(build: &cc::Build, trees: &[&Path]) -> Option<String> {
    if env::var_os("LUAU_INCLUDE_DIRS").is_some() {
        return None;
    }
    let mut inputs = Sha256::new();
    inputs.update(include_bytes!("build.rs"));
    let compiler = build.get_compiler();
    let archiver = build.get_archiver();
    // The archiver command also holds the whole environment of this process.
    // Leave that out: it differs from one run to the next.
    let commands = (
        compiler.path(),
        compiler.args(),
        compiler.get_envs().collect::<Vec<_>>(),
        archiver.get_program(),
        archiver.get_args().collect::<Vec<_>>(),
        COMPILER_ENVIRONMENT.map(env::var_os),
    );
    inputs.update(format!("{commands:?}"));
    for tree in trees {
        hash_tree(&mut inputs, tree);
    }
    Some(format!("{:x}", inputs.finalize()))
}

fn hash_tree(inputs: &mut Sha256, tree: &Path) {
    let mut entries = fs::read_dir(tree)
        .unwrap_or_else(|error| panic!("{}: {error}", tree.display()))
        .map(|entry| entry.expect("analyzer source entry").path())
        .collect::<Vec<_>>();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            hash_tree(inputs, &path);
            continue;
        }
        let contents =
            fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        // The name ends at the zero byte and the length bounds the contents,
        // so no two trees give the same bytes.
        inputs.update(path.as_os_str().as_encoded_bytes());
        inputs.update([0]);
        inputs.update((contents.len() as u64).to_le_bytes());
        inputs.update(contents);
    }
}
