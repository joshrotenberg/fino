use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

use fino::InterruptHandle;
use mlua::{Error, Function, Lua, LuaSerdeExt, Table, Value};
use serde::Deserialize;
use signal_hook::{consts::SIGINT, iterator::Signals};
use smolmachines::{ConnectOptions, Machine, NetworkPolicy};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    image: Option<String>,
    pack: Option<PathBuf>,
    target: Option<String>,
    network: Option<bool>,
}

// Signal handling belongs to the CLI. A scoped machine also needs its blocking
// guest exec woken up, in addition to the cooperative Luau interrupt.
#[derive(Default)]
pub(super) struct Local {
    interrupt: InterruptHandle,
    active: Mutex<Vec<Machine>>,
}

impl Local {
    pub fn provider(self: &Arc<Self>, lua: &Lua) -> mlua::Result<Table> {
        self.interrupt.install_vm_hook(lua);
        let local = self.clone();
        let provider = lua.create_table()?;
        provider.set(
            "with_machine",
            lua.create_function(move |lua, (options, callback): (Value, Function)| {
                let options = lua.from_value(options)?;
                local
                    .interrupt
                    .run(|| local.with_machine(lua, options, callback))
            })?,
        )?;
        Ok(provider)
    }

    pub fn run<T>(&self, evaluate: impl FnOnce() -> mlua::Result<T>) -> mlua::Result<T> {
        let mut signals = Signals::new([SIGINT])?;
        thread::scope(|scope| {
            struct Close(signal_hook::iterator::Handle);
            impl Drop for Close {
                fn drop(&mut self) {
                    self.0.close();
                }
            }
            let _close = Close(signals.handle());
            scope.spawn(|| {
                for _ in signals.forever() {
                    if !self.interrupt.request() {
                        let _ = signal_hook::low_level::emulate_default_handler(SIGINT);
                        continue;
                    }
                    let machines = self.active.lock().unwrap().clone();
                    for machine in machines.iter().rev() {
                        let _ = machine.stop();
                    }
                }
            });
            evaluate()
        })
    }

    fn with_machine(&self, lua: &Lua, options: Options, callback: Function) -> mlua::Result<Value> {
        if options
            .target
            .as_deref()
            .is_some_and(|target| target != "local")
            || options.network == Some(true)
        {
            return Err(Error::runtime(
                "this spike supports local machines with networking off",
            ));
        }
        let name = fresh_name()?;
        let machine = match (options.image, options.pack) {
            (Some(image), None) => Machine::builder(&name)
                .image(image)
                .network(false)
                .create_with(&ConnectOptions::local())
                .map_err(Error::external)?,
            (None, Some(pack)) => create_from_pack(&name, &pack)?,
            _ => return Err(Error::runtime("supply exactly one of image or pack")),
        };
        self.active.lock().unwrap().push(machine.clone());
        let outcome = self.use_machine(lua, &machine, callback);
        self.active.lock().unwrap().pop();
        delete_after(&machine, outcome)
    }

    fn use_machine(&self, lua: &Lua, machine: &Machine, callback: Function) -> mlua::Result<Value> {
        self.interrupt.check()?;
        start_offline(machine)?;
        self.interrupt.check()?;
        lua.scope(|scope| {
            let vm = lua.create_table()?;
            vm.set("name", machine.name())?;
            vm.set(
                "copy_in",
                scope.create_function(|_, (host, guest): (String, String)| {
                    machine.copy_in(host, &guest).map_err(Error::external)
                })?,
            )?;
            vm.set(
                "write_file",
                scope.create_function(|_, (path, data): (String, mlua::LuaString)| {
                    machine
                        .write_file(&path, data.as_bytes().to_vec())
                        .map_err(Error::external)
                })?,
            )?;
            vm.set(
                "exec",
                scope.create_function(|lua, argv: Vec<String>| {
                    self.interrupt.check()?;
                    let output = machine.exec(argv).map_err(Error::external)?;
                    self.interrupt.check()?;
                    let result = lua.create_table()?;
                    result.set("exit_code", output.exit_code)?;
                    result.set("stdout", lua.create_string(&output.stdout)?)?;
                    result.set("stderr", lua.create_string(&output.stderr)?)?;
                    Ok(result)
                })?,
            )?;
            callback.call(vm)
        })
    }
}

pub(super) fn delete_after<T, E>(machine: &Machine, outcome: Result<T, E>) -> Result<T, E>
where
    E: std::fmt::Display + From<std::io::Error>,
{
    match machine.delete() {
        Ok(()) => outcome,
        Err(error) => {
            let operation = outcome.err().map(|e| format!("{e}\n")).unwrap_or_default();
            Err(std::io::Error::other(format!(
                "{operation}could not delete {}: {error}",
                machine.name()
            ))
            .into())
        }
    }
}

pub(super) fn fresh_name() -> mlua::Result<String> {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(Error::external)?;
    Ok(format!("fino-{:032x}", u128::from_be_bytes(nonce)))
}

pub(super) fn start_offline(machine: &Machine) -> mlua::Result<()> {
    // A pack can carry a network policy. Block it before any guest code runs.
    if machine.network().map_err(Error::external)? != NetworkPolicy::Blocked {
        machine
            .update_network(&NetworkPolicy::Blocked)
            .map_err(Error::external)?;
    }
    machine.start().map_err(Error::external)?;
    if machine.network().map_err(Error::external)? != NetworkPolicy::Blocked {
        return Err(Error::runtime("expected a blocked guest network"));
    }
    Ok(())
}

// SDK 1.38.1 exposes pack export but no pack-specific create method. Use the
// matching local engine for create, then use the SDK handle for the full scope.
pub(super) fn create_from_pack(name: &str, pack: &Path) -> mlua::Result<Machine> {
    if pack.extension().is_none_or(|ext| ext != "smolmachine") {
        return Err(Error::runtime("pack must be a local .smolmachine file"));
    }
    let path = pack
        .canonicalize()
        .map_err(|e| Error::runtime(format!("{}: {e}", pack.display())))?;
    let machine = Machine::attach(name).map_err(Error::external)?;
    let output = smolmachines::engine_command()
        .map_err(Error::external)?
        .args(["machine", "create", "--name", name, "--from"])
        .arg(path)
        .output()?;
    if !output.status.success() {
        return Err(Error::runtime(format!(
            "creating {name} from pack ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(machine)
}
