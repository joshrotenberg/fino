use std::{io, path::Path};

use smolmachines::Machine;
use tokio::{
    process::Command,
    runtime::{Builder, Runtime},
};

use super::{Language, Run, WorkerOutput, capture};
use crate::smol;

const WORKDIR: &str = "/tmp/fino-code-work";
const REPLY: &str = "/tmp/fino-code-result.json";

pub(super) fn run(pack: &Path, workspace: &Path, job: &Run) -> io::Result<WorkerOutput> {
    let staging = tempfile::tempdir()?;
    super::staging::prepare(staging.path(), workspace, job)?;
    let module = job
        .invoke
        .as_ref()
        .map(|_| job.language.stage(staging.path(), &job.source))
        .transpose()?;
    in_guest(pack, staging.path(), |machine, runtime| {
        execute(machine, runtime, module.as_ref().map(|m| m.path()), job)
    })
}

pub(super) fn check(pack: &Path, workspace: &Path, witness: &Path) -> io::Result<()> {
    let staging = tempfile::tempdir()?;
    let job = Run {
        language: Language::Luau,
        source: std::fs::read_to_string(witness)?,
        argv: Vec::new(),
        files: Vec::new(),
        invoke: None,
    };
    super::staging::prepare(staging.path(), workspace, &job)?;
    let script = job.language.stage(staging.path(), &job.source)?;
    in_guest(pack, staging.path(), |machine, runtime| {
        let mut cmd = guest_exec(machine)?;
        cmd.args(["--workdir", WORKDIR, "--stream", "--", "fino", "check"])
            .arg(script.path().file_name().unwrap());
        let checked = runtime.block_on(capture(cmd, &[]))?;
        if checked.exit_code != Some(0) {
            return Err(io::Error::other(format!(
                "guest type check failed: {}{}",
                checked.stderr, checked.stdout
            )));
        }
        Ok(())
    })
}

// The blocking task owns the VM and slot through teardown, even after disconnect.
fn in_guest<T>(
    pack: &Path,
    staging: &Path,
    body: impl FnOnce(&Machine, &Runtime) -> io::Result<T>,
) -> io::Result<T> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let name = smol::fresh_name().map_err(|e| io::Error::other(e.to_string()))?;
    let machine =
        smol::create_from_pack(&name, pack).map_err(|e| io::Error::other(e.to_string()))?;
    let outcome = (|| {
        smol::start_offline(&machine).map_err(|e| io::Error::other(e.to_string()))?;
        machine
            .copy_in(staging, WORKDIR)
            .map_err(io::Error::other)?;
        body(&machine, &runtime)
    })();
    smol::delete_after(&machine, outcome)
}

fn guest_exec(machine: &Machine) -> io::Result<Command> {
    let mut cmd = Command::from(smolmachines::engine_command().map_err(io::Error::other)?);
    cmd.args(["machine", "exec", "--name", machine.name()]);
    Ok(cmd)
}

fn execute(
    machine: &Machine,
    runtime: &Runtime,
    module: Option<&Path>,
    job: &Run,
) -> io::Result<WorkerOutput> {
    machine
        .write_file(REPLY, Vec::new())
        .map_err(io::Error::other)?;
    let mut cmd = guest_exec(machine)?;
    cmd.args([
        "--workdir",
        WORKDIR,
        "--interactive",
        "--",
        "fino",
        "--code-worker",
        REPLY,
    ]);
    if let Some(path) = module {
        cmd.arg(path.file_name().unwrap());
    }
    let mut output = runtime.block_on(capture(cmd, &serde_json::to_vec(job)?))?;
    let mut read_result = guest_exec(machine)?;
    read_result.args(["--stream", "--timeout", "5s", "--", "cat", REPLY]);
    let reply = runtime.block_on(capture(read_result, &[]))?;
    if reply.exit_code != Some(0) {
        return Err(io::Error::other(format!(
            "reading guest result: {}",
            reply.stderr
        )));
    }
    output.reply = reply.stdout.into_bytes();
    output.machine = Some(machine.name().into());
    Ok(output)
}
