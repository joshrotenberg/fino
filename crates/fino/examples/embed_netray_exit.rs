//! Host-owned status for the opt-in NetRay fixture. See runtime-compat/netray.
use std::{env, error::Error, fs::File, io::Write, path::PathBuf, process::ExitCode};

use fino::{
    Entry, InterruptHandle,
    mlua::{self, Lua, Table, Value},
};

struct Proof(File);

impl Drop for Proof {
    fn drop(&mut self) {
        writeln!(self.0, "embedder guard dropped").expect("record guard drop");
    }
}

fn run() -> Result<u8, Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let reuse = args.next_if(|arg| arg == "--reuse").is_some();
    let entry = PathBuf::from(args.next().ok_or("missing staged entry")?);
    let mut proof = Proof(File::create_new(args.next().ok_or("missing proof path")?)?);

    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    ctx.raw_set("io", fino::standard_io(&lua)?)?;
    let Entry::Script(script) = fino::load_entry(&lua, &entry)? else {
        return Err("expected a marked NetRay script".into());
    };

    let invoke = |argv: Table| -> mlua::Result<u8> {
        let outcome = lua.create_table()?;
        interrupt.run(|| script.call::<()>((&ctx, argv, &outcome)))?;
        // A missing field would coerce to false if read as a Luau boolean.
        let Value::Boolean(rejected) = outcome.raw_get("rejected")? else {
            return Err(mlua::Error::runtime("missing NetRay outcome"));
        };
        Ok(u8::from(rejected))
    };

    let argv = lua.create_sequence_from(
        args.map(|arg| lua.create_string(arg.as_encoded_bytes()))
            .collect::<mlua::Result<Vec<_>>>()?,
    )?;
    let first = invoke(argv)?;
    let after = lua.load("return 17").eval::<u8>()?;
    writeln!(proof.0, "entry returned {first}, same VM evaluated {after}")?;
    if reuse {
        let second = invoke(lua.create_sequence_from(["compile", "--help"])?)?;
        writeln!(proof.0, "reused entry returned {second}")?;
    }
    Ok(first)
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    Ok(ExitCode::from(run()?))
}
