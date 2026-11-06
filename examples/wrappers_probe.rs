//! Bounded loading check; never starts a provider process or spends model turns.
use fino::Runtime;
use mlua::{Function, Table};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if roots.len() != 2 {
        return Err("pass paths to both claude-wrapper-lua and codex-wrapper-lua checkouts".into());
    }
    let runtime = Runtime::new()?;
    let lua = runtime.lua();
    let package: Table = lua.globals().get("package")?;
    let mut path: String = package.get("path")?;
    for root in &roots {
        let root = root.canonicalize()?;
        path = format!(
            "{}/lua/?.lua;{}/lua/?/init.lua;{path}",
            root.display(),
            root.display()
        );
    }
    package.set("path", path)?;
    println!("Embedded {}", lua.globals().get::<String>("_VERSION")?);
    let require: Function = lua.globals().get("require")?;
    let mut failed = false;
    for name in ["claude_wrapper", "codex_wrapper"] {
        match require.call::<Table>(name) {
            Ok(module) => {
                println!("{name}: Lua module loaded");
                // .new() loads the wrapper's runtime, but does not start a CLI.
                let result = module
                    .get::<Function>("new")?
                    .call::<(Option<Table>, Option<Table>)>(lua.create_table()?);
                match result {
                    Ok((Some(_), _)) => println!("{name}: client constructed (no provider run)"),
                    Ok((None, error)) => {
                        failed = true;
                        println!(
                            "{name}: constructor rejected: {}",
                            error
                                .map(|e| e.get::<String>("message"))
                                .transpose()?
                                .unwrap_or_default()
                        );
                    }
                    Err(error) => {
                        failed = true;
                        println!("{name}: runtime unavailable: {error}");
                    }
                }
            }
            Err(error) => {
                failed = true;
                println!("{name}: module unavailable: {error}");
            }
        }
    }
    if failed {
        return Err("wrapper compatibility probe failed; no provider was started".into());
    }
    Ok(())
}
