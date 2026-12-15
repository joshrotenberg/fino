//! One Moontrace-shaped call between two caller-owned VMs. See runtime-compat/moontrace.
use std::path::Path;

use fino::mlua::{
    Error, FromLua, Function, Integer, IntoLua, Lua, MultiValue, Result, Table, Value,
};

struct Request {
    width: Integer,
    y_start: Integer,
    y_end: Integer,
    aovs: bool,
}

struct Reply {
    color: Vec<u8>,
    albedo: Vec<u8>,
    normal: Vec<u8>,
    direct_clamped: Integer,
    direct_tests: Integer,
}

// Avoid numeric string coercion and Luau truthiness at the host boundary.
fn integer(table: &Table, key: &str) -> Result<Integer> {
    table
        .raw_get::<Value>(key)?
        .as_integer()
        .ok_or_else(|| Error::runtime(format!("expected integer {key}")))
}

fn bytes(table: &Table, key: &str) -> Result<Vec<u8>> {
    let Value::String(value) = table.raw_get(key)? else {
        return Err(Error::runtime(format!("expected string {key}")));
    };
    Ok(value.as_bytes().to_vec())
}

impl FromLua for Request {
    fn from_lua(value: Value, lua: &Lua) -> Result<Self> {
        let args = Table::from_lua(value, lua)?;
        let Value::Boolean(aovs) = args.raw_get("aovs")? else {
            return Err(Error::runtime("expected boolean aovs"));
        };
        Ok(Self {
            width: integer(&args, "width")?,
            y_start: integer(&args, "yStart")?,
            y_end: integer(&args, "yEnd")?,
            aovs,
        })
    }
}

fn render(child: &Lua, worker: &Function, request: Request) -> Result<Reply> {
    let args = child.create_table()?;
    args.raw_set("width", request.width)?;
    args.raw_set("yStart", request.y_start)?;
    args.raw_set("yEnd", request.y_end)?;
    args.raw_set("aovs", request.aovs)?;

    let results = worker.call::<MultiValue>(&args)?.into_vec();
    let [Value::Table(tile)] = results.as_slice() else {
        return Err(Error::runtime("expected one worker reply table"));
    };
    assert_eq!(integer(&args, "width")?, 0);
    let stats: Table = tile.raw_get("stats")?;
    Ok(Reply {
        color: bytes(tile, "color")?,
        albedo: bytes(tile, "albedo")?,
        normal: bytes(tile, "normal")?,
        direct_clamped: integer(&stats, "directClamped")?,
        direct_tests: integer(&stats, "directTests")?,
    })
}

impl IntoLua for Reply {
    fn into_lua(self, lua: &Lua) -> Result<Value> {
        let stats = lua.create_table()?;
        stats.raw_set("directClamped", self.direct_clamped)?;
        stats.raw_set("directTests", self.direct_tests)?;
        let tile = lua.create_table()?;
        tile.raw_set("color", lua.create_string(self.color)?)?;
        tile.raw_set("albedo", lua.create_string(self.albedo)?)?;
        tile.raw_set("normal", lua.create_string(self.normal)?)?;
        tile.raw_set("stats", stats)?;
        Ok(Value::Table(tile))
    }
}

fn main() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/moontrace");
    let caller_path = dir.join("caller.luau");
    let worker_path = dir.join("worker.luau");
    fino::check_file(&caller_path).map_err(Error::runtime)?;
    fino::check_file(&worker_path).map_err(Error::runtime)?;

    let parent = Lua::new();
    let child = Lua::new();
    assert_ne!(parent.globals().to_pointer(), child.globals().to_pointer());
    let run: Function = fino::load_module(&parent, &caller_path)?.raw_get("run")?;
    let worker: Function = fino::load_module(&child, &worker_path)?.raw_get("renderTile")?;

    let mut calls = 0;
    parent.scope(|scope| {
        let render_tile = scope.create_function_mut(|_, request: Request| {
            calls += 1;
            render(&child, &worker, request)
        })?;
        run.call::<()>(render_tile)
    })?;
    assert_eq!(calls, 1);
    Ok(())
}
