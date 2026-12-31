use std::{
    collections::BTreeMap,
    error::Error,
    ffi::{OsStr, OsString},
    fmt,
    fs::{self, File, Permissions},
    io::{self, Read, Seek, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use fino::{DeadlineExceeded, Interrupted, mlua};
use rustix::fs::{Mode, OFlags};
use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;
use sha2::{Digest, Sha256};
use signal_hook::{
    consts::{SIGINT, SIGTERM},
    flag,
};

use super::{publish::Artifact, read_file};

const USAGE: &str = "\
Usage: fino --mcp mcp serve-offline --engine SMOLVM --pack PACK --pack-sha256 SHA256
       --guest-runner LINUX_FINO --artifact ARTIFACT [--root DIR --input NAME ...]";
const ENGINE_VERSION: &str = "smolvm 1.37.5";
const MACHINE: &str = "fino-offline";
const GUEST: &str = "/tmp/fino-offline";
const MAX_INPUTS: usize = 16;
const MAX_METADATA: u64 = 64 * 1024;
const STARTUP: Duration = Duration::from_secs(20);
const CLEANUP: Duration = Duration::from_secs(5);

struct Options<'a> {
    engine: &'a OsStr,
    pack: &'a Path,
    expected_pack: &'a str,
    runner: &'a Path,
    artifact: &'a Path,
    root: Option<&'a Path>,
    inputs: Vec<&'a str>,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [OsString]) -> Result<Self, Box<dyn Error>> {
        let (pairs, remainder) = args.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err(USAGE.into());
        }
        let mut flags = BTreeMap::new();
        let mut inputs = Vec::new();
        for pair in pairs {
            let key = pair[0].to_str().ok_or(USAGE)?;
            let value = pair[1].as_os_str();
            match key {
                "--input" => {
                    let name = value.to_str().ok_or("--input expects a UTF-8 filename")?;
                    if name.contains(':') || Path::new(name).file_name() != Some(OsStr::new(name)) {
                        return Err("--input expects a basename without a colon".into());
                    }
                    if inputs.contains(&name) || inputs.len() == MAX_INPUTS {
                        return Err("--input names must be distinct and limited to 16 files".into());
                    }
                    inputs.push(name);
                }
                "--engine" | "--pack" | "--pack-sha256" | "--guest-runner" | "--artifact"
                | "--root" => {
                    if flags.insert(key, value).is_some() {
                        return Err(format!("duplicate option {key}").into());
                    }
                }
                _ => return Err(USAGE.into()),
            }
        }

        let root = flags.get("--root").copied().map(Path::new);
        if root.is_some() == inputs.is_empty() {
            return Err("--root and at least one --input are required together".into());
        }
        let required = |key| flags.get(key).copied().ok_or(USAGE);
        let expected_pack = required("--pack-sha256")?.to_str().ok_or(USAGE)?;
        if expected_pack.len() != 64 || !expected_pack.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("--pack-sha256 expects a 64-character SHA-256".into());
        }
        Ok(Self {
            engine: required("--engine")?,
            pack: Path::new(required("--pack")?),
            expected_pack,
            runner: Path::new(required("--guest-runner")?),
            artifact: Path::new(required("--artifact")?),
            root,
            inputs,
        })
    }
}

#[derive(Clone, Copy)]
struct Budget<'a> {
    deadline: Option<Instant>,
    cancelled: Option<&'a AtomicBool>,
}

impl Budget<'_> {
    fn check(self) -> mlua::Result<()> {
        if self
            .cancelled
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            return Err(mlua::Error::external(Interrupted));
        }
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(mlua::Error::external(DeadlineExceeded));
        }
        Ok(())
    }
}

pub(super) fn run(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        writeln!(crate::cli_stdout::stdout(), "{USAGE}")?;
        return Ok(());
    }
    let options = Options::parse(args)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    flag::register(SIGINT, cancelled.clone())?;
    flag::register(SIGTERM, cancelled.clone())?;
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        signal_hook::low_level::register(SIGTERM, || {
            crate::note_termination(Duration::ZERO);
        })
    }?;
    let budget = Budget {
        deadline: Some(Instant::now() + STARTUP),
        cancelled: Some(&cancelled),
    };

    let workspace = tempfile::Builder::new()
        .prefix("fino-offline-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let snapshot = workspace.path().join("runtime.smolmachine");
    let pack_digest = snapshot_file(options.pack, &snapshot, budget)?;
    if !pack_digest.eq_ignore_ascii_case(options.expected_pack) {
        return Err("pack SHA-256 does not match the requested identity".into());
    }
    let runner = workspace.path().join("fino");
    let runner_digest = snapshot_file(options.runner, &runner, budget)?;
    budget.check()?;
    let artifact = Artifact::read(options.artifact)?;
    budget.check()?;
    let root = artifact.resolve_root(options.root)?;
    if root != options.root {
        return Err("this artifact does not declare read_file".into());
    }
    let package = workspace.path().join("tool.finomcp");
    fs::write(&package, artifact.bytes())?;
    let artifact_digest = format!("{:x}", Sha256::digest(artifact.bytes()));

    let staged = workspace.path().join("inputs");
    fs::create_dir(&staged)?;
    if let Some(root) = root {
        let directory = File::from(rustix::fs::open(
            root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        for (index, name) in options.inputs.iter().enumerate() {
            budget.check()?;
            let input = read_file(&directory, name)
                .map_err(|error| format!("could not stage input {name:?}: {error}"))?;
            // Snapshot by index so a case-folding temp volume cannot merge input names.
            budget.check()?;
            fs::write(staged.join(index.to_string()), input)?;
        }
    }
    let engine = Engine {
        program: options.engine,
        state: workspace.path().join("engine"),
    };
    let version = capture(engine.command().arg("--version"), budget)?;
    if std::str::from_utf8(&version)?.trim() != ENGINE_VERSION {
        return Err(format!("offline execution expects {ENGINE_VERSION}").into());
    }
    let mut machine = Machine {
        engine,
        storage: None,
    };
    let outcome = (|| {
        machine.start(&snapshot, budget)?;
        machine.exec(["mkdir", GUEST, &format!("{GUEST}/inputs")], budget)?;
        let guest_runner = format!("{GUEST}/fino");
        let guest_artifact = format!("{GUEST}/tool.finomcp");
        machine.copy(&runner, &guest_runner, "755", budget)?;
        machine.copy(&package, &guest_artifact, "644", budget)?;
        for (index, name) in options.inputs.into_iter().enumerate() {
            machine.copy(
                &staged.join(index.to_string()),
                &format!("{GUEST}/inputs/{name}"),
                "644",
                budget,
            )?;
        }
        let checksums = machine.exec(["sha256sum", &guest_runner, &guest_artifact], budget)?;
        let digests = std::str::from_utf8(&checksums)?
            .lines()
            .map(|line| line.split_whitespace().next());
        if !digests.eq([Some(runner_digest.as_str()), Some(artifact_digest.as_str())]) {
            return Err("staged runner or artifact differs from its selected input".into());
        }
        machine.serve(&guest_runner, &guest_artifact, &cancelled)
    })();
    if let Err(error) = &outcome
        && error.is::<UnsettledClient>()
    {
        return Err(format!(
            "{error}. Preserved offline state in {}",
            workspace.keep().display()
        )
        .into());
    }
    if let Err(error) = machine.cleanup() {
        let state = workspace.keep();
        return Err(match outcome {
            Ok(()) => format!(
                "could not verify offline guest cleanup in {}: {error}",
                state.display()
            ),
            Err(original) => format!(
                "{original}; could not verify offline guest cleanup in {}: {error}",
                state.display()
            ),
        }
        .into());
    }
    workspace.close()?;
    outcome
}

fn snapshot_file(
    source: &Path,
    destination: &Path,
    budget: Budget<'_>,
) -> Result<String, Box<dyn Error>> {
    let mut source = File::from(rustix::fs::open(
        source,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    if !source.metadata()?.is_file() {
        return Err("expected a regular pack or guest runner file".into());
    }
    let mut destination = File::create(destination)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        budget.check()?;
        let length = source.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        destination.write_all(&buffer[..length])?;
        digest.update(&buffer[..length]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

struct Engine<'a> {
    program: &'a OsStr,
    state: PathBuf,
}

impl Engine<'_> {
    fn command(&self) -> Command {
        let mut command = Command::new(self.program);
        command.process_group(0).stdin(Stdio::null());
        command
    }

    fn machine(&self, action: &str) -> Command {
        let mut command = self.command();
        command
            .args(["machine", action, "--state-dir"])
            .arg(&self.state);
        command
    }
}

struct Machine<'a> {
    engine: Engine<'a>,
    storage: Option<PathBuf>,
}

impl Machine<'_> {
    fn start(&mut self, pack: &Path, budget: Budget<'_>) -> Result<(), Box<dyn Error>> {
        let mut create = self.engine.machine("create");
        create
            .arg("--from")
            .arg(pack)
            .args(["--name", MACHINE, "--cpus", "1", "--mem", "512"]);
        capture(&mut create, budget)?;
        self.storage = Some(self.data_dir(budget)?);
        self.check_policy(budget)?;
        capture(
            self.engine.machine("start").args(["--name", MACHINE]),
            budget,
        )?;
        self.check_policy(budget)?;
        for args in [
            &["ip", "route", "show", "default"][..],
            &["ip", "-6", "route", "show", "default"],
        ] {
            if !std::str::from_utf8(&self.exec(args.iter().copied(), budget)?)?
                .trim()
                .is_empty()
            {
                return Err("offline guest has a default route".into());
            }
        }
        Ok(())
    }

    fn data_dir(&self, budget: Budget<'_>) -> Result<PathBuf, Box<dyn Error>> {
        let output = capture(
            self.engine.machine("data-dir").args(["--name", MACHINE]),
            budget,
        )?;
        let path = Path::new(std::str::from_utf8(&output)?.trim()).canonicalize()?;
        let state = self.engine.state.canonicalize()?;
        if !path.is_dir() || path == state || !path.starts_with(&state) {
            return Err(
                "SmolVM did not report a machine data directory inside the private state".into(),
            );
        }
        Ok(path)
    }

    fn inspect(&self, budget: Budget<'_>) -> Result<Option<Value>, Box<dyn Error>> {
        let report = capture(self.engine.machine("ls").arg("--json"), budget)?;
        let mut machines: Vec<Value> = serde_json::from_slice(&report)?;
        match machines.pop() {
            None => Ok(None),
            Some(machine) if machines.is_empty() && machine["name"] == MACHINE => Ok(Some(machine)),
            _ => Err("unexpected machine in the private SmolVM inventory".into()),
        }
    }

    fn check_policy(&self, budget: Budget<'_>) -> Result<(), Box<dyn Error>> {
        let machine = self
            .inspect(budget)?
            .ok_or("offline guest not in SmolVM inventory")?;
        if machine["network"] != false
            || ["mounts", "disks", "ports", "shared_folders", "credentials"]
                .iter()
                .any(|key| {
                    !machine.get(key).is_some_and(|field| {
                        field.as_u64() == Some(0)
                            || field.as_array().is_some_and(Vec::is_empty)
                            || field.as_object().is_some_and(serde_json::Map::is_empty)
                    })
                })
        {
            return Err(
                "guest requires networking disabled with no attachments or credentials".into(),
            );
        }
        Ok(())
    }

    fn guest_command(&self) -> Command {
        let mut command = self.engine.machine("exec");
        command.args(["--name", MACHINE, "--stream"]);
        command
    }

    fn exec<'a>(
        &self,
        args: impl IntoIterator<Item = &'a str>,
        budget: Budget<'_>,
    ) -> Result<Vec<u8>, Box<dyn Error>> {
        capture(
            self.guest_command()
                .args(["--timeout", "10s", "--"])
                .args(args),
            budget,
        )
    }

    fn copy(
        &self,
        source: &Path,
        destination: &str,
        mode: &str,
        budget: Budget<'_>,
    ) -> Result<(), Box<dyn Error>> {
        let mut command = self.engine.machine("cp");
        command
            .args(["--mode", mode])
            .arg(source)
            .arg(format!("{MACHINE}:{destination}"));
        capture(&mut command, budget)?;
        Ok(())
    }

    fn serve(
        &self,
        runner: &str,
        artifact: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), Box<dyn Error>> {
        let budget = Budget {
            deadline: None,
            cancelled: Some(cancelled),
        };
        budget.check()?;
        let mut child = self
            .guest_command()
            .args([
                "--interactive",
                "--",
                runner,
                "--mcp",
                "mcp",
                "serve",
                "--root",
                &format!("{GUEST}/inputs"),
                "--artifact",
                artifact,
            ])
            .stdin(Stdio::inherit())
            .spawn()?;
        let status = wait(&mut child, budget)?;
        if !status.success() {
            return Err(format!("offline guest MCP server exited with {status}").into());
        }
        Ok(())
    }

    fn cleanup(&self) -> Result<(), Box<dyn Error>> {
        let budget = Budget {
            deadline: Some(Instant::now() + CLEANUP),
            cancelled: None,
        };
        let storage = if self.inspect(budget)?.is_some() {
            // Cancellation can arrive between machine creation and the first data-dir lookup.
            let storage = self
                .storage
                .clone()
                .map_or_else(|| self.data_dir(budget), Ok);
            capture(
                self.engine
                    .machine("delete")
                    .args(["--name", MACHINE, "--force"]),
                budget,
            )?;
            Some(storage?)
        } else {
            self.storage.clone()
        };
        let storage_exists = storage.as_ref().map(|path| path.try_exists()).transpose()?;
        if self.inspect(budget)?.is_some() || storage_exists == Some(true) {
            return Err("machine or its storage survived deletion".into());
        }
        Ok(())
    }
}

fn capture(command: &mut Command, budget: Budget<'_>) -> Result<Vec<u8>, Box<dyn Error>> {
    budget.check()?;
    let mut output = tempfile::tempfile()?;
    let mut child = command.stdout(output.try_clone()?).spawn()?;
    let status = wait(&mut child, budget)?;
    if !status.success() {
        return Err(format!("SmolVM command failed with {status}").into());
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_METADATA {
        return Err("SmolVM metadata exceeded 64 KiB".into());
    }
    Ok(bytes)
}

#[derive(Debug)]
struct UnsettledClient {
    original: Box<dyn Error>,
    cleanup: io::Error,
}

impl fmt::Display for UnsettledClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}; could not reap the SmolVM client: {}",
            self.original, self.cleanup
        )
    }
}

impl Error for UnsettledClient {}

fn wait(child: &mut Child, budget: Budget<'_>) -> Result<ExitStatus, Box<dyn Error>> {
    let original: Box<dyn Error> = loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break error.into(),
        }
        if let Err(error) = budget.check() {
            break error.into();
        }
        thread::sleep(Duration::from_millis(5));
    };

    // The client has not been reaped, so its process group ID is still ours.
    let pid = Pid::from_raw(child.id() as i32).expect("child PID");
    if kill_process_group(pid, Signal::KILL).is_err() {
        let _ = child.kill();
    }
    // On macOS a process that is being forked can miss a signal sent to its
    // group. Repeat it until only zombies are left, which is an error there.
    #[cfg(not(target_os = "linux"))]
    for _ in 0..250 {
        thread::sleep(Duration::from_millis(1));
        if kill_process_group(pid, Signal::KILL).is_err() {
            break;
        }
    }
    let stop = Instant::now() + Duration::from_secs(2);
    let cleanup = loop {
        match child.try_wait() {
            Ok(Some(_)) => return Err(original),
            Ok(None) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break error,
        }
        if Instant::now() >= stop {
            break io::Error::new(io::ErrorKind::TimedOut, "no exit after SIGKILL");
        }
        thread::sleep(Duration::from_millis(5));
    };
    Err(UnsettledClient { original, cleanup }.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_checks_storage_even_if_startup_did_not_record_it() -> Result<(), Box<dyn Error>> {
        let scratch = tempfile::tempdir()?;
        let program = scratch.path().join("engine");
        fs::write(
            &program,
            r#"#!/bin/sh
set -eu
state="$4"
case "$2" in
  ls)
    if test -e "$state/record"; then
      printf '[{"name":"fino-offline"}]\n'
    else
      printf '[]\n'
    fi ;;
  data-dir) printf '%s/vm\n' "$state" ;;
  delete)
    rm "$state/record"
    if ! test -e "$state/keep-storage"; then
      rmdir "$state/vm"
    fi ;;
  *) exit 9 ;;
esac
"#,
        )?;
        fs::set_permissions(&program, Permissions::from_mode(0o700))?;
        for keep_storage in [false, true] {
            let state = tempfile::tempdir_in(scratch.path())?;
            fs::create_dir(state.path().join("vm"))?;
            fs::write(state.path().join("record"), b"")?;
            if keep_storage {
                fs::write(state.path().join("keep-storage"), b"")?;
            }
            let machine = Machine {
                engine: Engine {
                    program: program.as_os_str(),
                    state: state.path().to_owned(),
                },
                storage: None,
            };
            let outcome = machine.cleanup();
            assert!(!state.path().join("record").exists());
            if keep_storage {
                assert!(
                    outcome
                        .unwrap_err()
                        .to_string()
                        .contains("survived deletion")
                );
            } else {
                outcome?;
            }
        }
        Ok(())
    }
}
