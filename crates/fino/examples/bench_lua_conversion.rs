use std::{env, error::Error, fs, hint::black_box, io, path::Path, time::Instant};

use fino::{
    lua_conversion::{Dialect, convert_module, marked_dialect},
    mlua::chunk::Compiler,
};
use serde::Serialize;

const SAMPLES: usize = 21;

struct Module {
    name: String,
    lua: String,
    luau: String,
    dialect: Dialect,
}

#[derive(Serialize)]
struct Compilation {
    modules: usize,
    source_bytes: usize,
    luau_ms: Vec<f64>,
    conversion_ms: Vec<f64>,
    conversion_and_compile_ms: Vec<f64>,
}

fn inputs(source: &Path, emitted: &Path) -> Result<Vec<Module>, Box<dyn Error>> {
    let mut paths = Vec::new();
    for dir in [source.to_owned(), source.join("rocks")] {
        for file in fs::read_dir(dir)? {
            let path = file?.path();
            if path.extension().is_some_and(|extension| extension == "lua") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let relative = path.strip_prefix(source)?;
            let name = relative.to_string_lossy().into_owned();
            let lua = fs::read_to_string(&path)?;
            let luau = fs::read_to_string(emitted.join(relative))?;
            let dialect = marked_dialect(&lua).ok_or_else(|| format!("{name}: missing dialect"))?;
            if convert_module(&name, &lua, dialect)?.luau != luau {
                return Err(format!("{name}: CLI and embedded conversion differ").into());
            }
            Ok(Module {
                name,
                lua,
                luau,
                dialect,
            })
        })
        .collect()
}

fn measure<E>(batch: usize, mut trial: impl FnMut() -> Result<(), E>) -> Result<Vec<f64>, E> {
    for _ in 0..batch {
        trial()?;
    }
    (0..SAMPLES)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..batch {
                trial()?;
            }
            Ok(start.elapsed().as_secs_f64() * 1_000.0 / batch as f64)
        })
        .collect()
}

fn benchmark(modules: &[Module], batch: usize) -> Result<Compilation, Box<dyn Error>> {
    let compiler = Compiler::new().set_type_info_level(1);
    Ok(Compilation {
        modules: modules.len(),
        source_bytes: modules.iter().map(|module| module.lua.len()).sum(),
        luau_ms: measure(batch, || {
            for module in modules {
                black_box(compiler.compile(black_box(&module.luau))?);
            }
            Ok::<_, fino::mlua::Error>(())
        })?,
        conversion_ms: measure(batch, || {
            for module in modules {
                black_box(convert_module(
                    &module.name,
                    black_box(&module.lua),
                    module.dialect,
                )?);
            }
            Ok::<_, fino::lua_conversion::Diagnostic>(())
        })?,
        conversion_and_compile_ms: measure(batch, || {
            for module in modules {
                let emitted = convert_module(&module.name, black_box(&module.lua), module.dialect)?;
                black_box(compiler.compile(&emitted.luau)?);
            }
            Ok::<_, Box<dyn Error>>(())
        })?,
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [source, emitted] = args.as_slice() else {
        return Err("usage: bench_lua_conversion SOURCE_DIR EMITTED_DIR".into());
    };
    let modules = inputs(Path::new(source), Path::new(emitted))?;
    let bridge = modules
        .iter()
        .find(|module| module.name == "check-values.lua")
        .ok_or("missing check-values.lua")?;
    let report = serde_json::json!({
        "bridge": benchmark(std::slice::from_ref(bridge), 800)?,
        "all_lua": benchmark(&modules, 15)?,
    });
    serde_json::to_writer(io::stdout().lock(), &report)?;
    Ok(())
}
