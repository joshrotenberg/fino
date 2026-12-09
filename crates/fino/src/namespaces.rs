//! Optional built-in imports and their grants in a caller-owned VM.

use mlua::{Error, Function, Lua, LuaString, Table, Value};

/// The optional built-in namespaces available during checking and bundling.
/// Give the target VM the corresponding providers before it loads any code.
#[derive(Clone, Copy, Debug, Default)]
pub struct Namespaces {
    lune_fs: bool,
    mcp: bool,
}

impl Namespaces {
    /// Include the read-only `@lune/fs` compatibility subset.
    pub fn with_lune_fs(mut self) -> Self {
        self.lune_fs = true;
        self
    }

    /// Include `@fino/mcp` when checking a direct script.
    #[cfg(feature = "mcp")]
    pub fn with_mcp(mut self) -> Self {
        self.mcp = true;
        self
    }

    pub(crate) fn for_vm(lua: &Lua) -> Self {
        Self {
            lune_fs: lua.app_data_ref::<LuneFs>().is_some(),
            mcp: lua.app_data_ref::<McpEnabled>().is_some(),
        }
    }

    pub(crate) fn require(self, namespace: Namespace, bundled: bool) -> Result<(), &'static str> {
        match namespace {
            Namespace::LuneFs if !self.lune_fs => {
                Err("@lune/fs requires a filesystem grant (fino::install_lune_fs)")
            }
            Namespace::Mcp if bundled => Err("@fino/mcp is only available for direct script runs"),
            Namespace::Mcp if !self.mcp => {
                Err("@fino/mcp requires opt-in (fino --mcp or fino::mcp::install)")
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Namespace {
    LuneFs,
    Mcp,
}

pub(crate) struct McpEnabled;

struct LuneFs {
    read: Function,
    list: Function,
}

/// Grant `@lune/fs` access to the `read` and `list` functions of a Fino
/// filesystem provider in this VM. Install once, before loading code.
/// This captures those functions without adding globals or activating disk access.
pub fn install_lune_fs(lua: &Lua, provider: &Table) -> mlua::Result<()> {
    if provider.weak_lua() != &lua.weak() {
        return Err(Error::runtime(
            "@lune/fs provider belongs to a different Lua VM",
        ));
    }
    if lua.app_data_ref::<LuneFs>().is_some() {
        return Err(Error::runtime("@lune/fs is already installed in this VM"));
    }
    let read = provider.raw_get("read")?;
    let list = provider.raw_get("list")?;
    lua.set_app_data(LuneFs { read, list });
    Ok(())
}

pub(crate) fn lune_fs(lua: &Lua) -> mlua::Result<Table> {
    Namespaces::for_vm(lua)
        .require(Namespace::LuneFs, false)
        .map_err(Error::runtime)?;
    let grant = lua
        .app_data_ref::<LuneFs>()
        .expect("validated filesystem grant");
    let list = grant.list.clone();
    let module = lua.create_table()?;
    module.raw_set("readFile", &grant.read)?;
    module.raw_set(
        "readDir",
        lua.create_function(move |lua, path: Value| {
            let Value::String(path) = path else {
                return Err(Error::runtime("readDir expects a string path"));
            };
            let entries: Table = list.call(path)?;
            let names = lua.create_table_with_capacity(entries.raw_len(), 0)?;
            for (index, entry) in entries.sequence_values::<Table>().enumerate() {
                names.raw_set(index + 1, entry?.raw_get::<LuaString>("name")?)?;
            }
            Ok(names)
        })?,
    )?;
    module.set_readonly(true);
    Ok(module)
}
