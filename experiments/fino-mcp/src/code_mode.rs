use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{OpenOptions, Permissions},
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tower_mcp::{CallToolResult, McpRouter, StdioTransport, ToolBuilder, extract::RawArgs};

use crate::{
    Program, client,
    publication::{Contract, Sample},
};

#[cfg(feature = "smol")]
mod packed;
#[cfg(feature = "smol")]
mod staging;

const SHEBANG: &str = "#!/usr/bin/env fino\n";
const MAX_REPLY: u64 = 1024 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Language {
    Fino,
    Luau,
}

impl Language {
    fn suffix(self) -> &'static str {
        match self {
            Self::Fino => "fino",
            Self::Luau => "luau",
        }
    }

    fn inline(self) -> fino::InlineLanguage {
        match self {
            Self::Fino => fino::InlineLanguage::Fino,
            Self::Luau => fino::InlineLanguage::Luau,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Invoke {
    member: String,
    args: serde_json::Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    language: Language,
    source: String,
    #[serde(default)]
    argv: Vec<String>,
    invoke: Option<Invoke>,
    // Staging belongs to the host. Existing guest workers accept the same job
    // protocol as before and never see host-side file selections.
    #[serde(default, skip_serializing)]
    files: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    run_id: String,
    name: String,
    publish: Option<Contract>,
}

struct Completed {
    language: Language,
    source: String,
    invocation: Option<Sample>,
}

struct Session {
    workspace: PathBuf,
    aliases: fino::ModuleAliases,
    #[cfg(feature = "smol")]
    pack: Option<PathBuf>,
    #[cfg(feature = "smol")]
    slots: Arc<tokio::sync::Semaphore>,
    runs: Mutex<HashMap<String, Arc<Completed>>>,
}

// The worker uses the CLI evaluator and its normal streams. A separate file
// carries the first returned value so printed text never becomes protocol data.
pub(super) fn worker(
    reply: &Path,
    module: Option<&Path>,
    aliases: &fino::ModuleAliases,
) -> Result<u8, Box<dyn std::error::Error>> {
    let run: Run = serde_json::from_reader(io::stdin().lock())?;
    let argv: Vec<_> = run.argv.into_iter().map(OsString::from).collect();
    let file = OpenOptions::new().write(true).open(reply)?;
    let program = if let Some(invoke) = &run.invoke {
        Program::Export(
            module.ok_or("missing staged module")?,
            &invoke.member,
            &invoke.args,
        )
    } else {
        Program::Inline(run.language.inline(), &run.source)
    };
    Ok(client::run_script(program, &argv, aliases, Some(file))?)
}

#[tokio::main(flavor = "current_thread")]
pub(super) async fn serve(
    workspace: &Path,
    aliases: &fino::ModuleAliases,
    pack: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let workspace = workspace.canonicalize()?;
    if !workspace.is_dir() {
        return Err("expected a workspace directory".into());
    }
    #[cfg(not(feature = "smol"))]
    if pack.is_some() {
        return Err("--smol-pack requires a Fino build with the smol feature".into());
    }
    let pack = pack.map(Path::canonicalize).transpose()?;
    if let Some(path) = &pack
        && (!path.is_file() || path.extension().is_none_or(|ext| ext != "smolmachine"))
    {
        return Err("expected a local .smolmachine file for --smol-pack".into());
    }
    let packed = pack.is_some();
    let search = crate::catalog::search_tool(aliases, workspace.clone())?;
    let session = Arc::new(Session {
        workspace,
        aliases: aliases.clone(),
        #[cfg(feature = "smol")]
        pack,
        #[cfg(feature = "smol")]
        slots: Arc::new(tokio::sync::Semaphore::new(2)),
        runs: Mutex::default(),
    });
    let runner = Arc::clone(&session);
    let mut input_schema = json!({
        "type":"object", "additionalProperties":false, "required":["language","source"],
        "properties":{"language":{"type":"string","enum":["fino","luau"]}, "source":{"type":"string"},
                      "argv":{"type":"array","items":{"type":"string"}},
                      "invoke":{"type":"object","additionalProperties":false,"required":["member","args"],
                                "properties":{"member":{"type":"string"},"args":{"type":"object"}}}}
    });
    let mut description = String::from(
        "Evaluate source in the workspace. Fino Lisp has ctx and argv bindings. In Luau, bind them with 'local ctx, argv = ...'. For an importable module, supply invoke with an exported member and named args. The worker calls member(ctx, args). Use search to discover callable imports. Return the value, CLI streams, exit code, and a session-local run ID.",
    );
    if packed {
        description.push_str(" Every run uses a fresh offline Smol VM. Literal relative imports and their workspace dependencies are staged automatically. List only input data or dynamically selected modules in files. Paths are relative to the workspace.");
        input_schema["properties"]["files"] = json!({"type":"array","items":{"type":"string","minLength":1},
            "description":"Explicit input files. Literal module imports are staged automatically."});
    }
    let run = ToolBuilder::new("run")
        .description(description)
        .input_schema(input_schema)
        .output_schema(json!({
            "type":"object", "required":["run_id","value","exit_code","stdout","stderr"],
            "properties":{"run_id":{"type":"string"}, "value":{}, "exit_code":{"type":"integer"},
                          "stdout":{"type":"string"}, "stderr":{"type":"string"},
                          "execution":{"type":"object","properties":{"backend":{"type":"string"},"machine":{"type":"string"},"network":{"type":"boolean"}}}}
        }))
        .extractor_handler((), move |RawArgs(args): RawArgs| {
            let session = Arc::clone(&runner);
            async move {
                let result = match serde_json::from_value(args) {
                    Ok(job) => session.run(job).await,
                    Err(e) => Err(e.into()),
                };
                Ok(result.unwrap_or_else(|e| CallToolResult::error(e.to_string())))
            }
        }).build();
    let scalar = json!({"type":"string","enum":["string","number","boolean"]});
    let save = ToolBuilder::new("save")
        .description("Save a completed run under the given filename stem in the workspace as an executable shebang script. For a run with invoke, provide publish to type-check and index that module for future callers in this workspace.")
        .input_schema(json!({
            "type":"object", "additionalProperties":false, "required":["run_id","name"],
            "properties":{"run_id":{"type":"string"}, "name":{"type":"string","minLength":1},
                          "publish":{"type":"object","additionalProperties":false,"required":["description","inputs","returns"],
                                     "properties":{"description":{"type":"string","minLength":1},
                                                   "inputs":{"type":"object","additionalProperties":scalar}, "returns":scalar}}}
        }))
        .output_schema(json!({
            "type":"object", "required":["run_id","language","path"],
            "properties":{"run_id":{"type":"string"}, "language":{"type":"string","enum":["fino","luau"]}, "path":{"type":"string"},"binding":{"type":"object"}}
        }))
        .non_destructive()
        .extractor_handler((), move |RawArgs(args): RawArgs| {
            let session = Arc::clone(&session);
            async move {
                let result = tokio::task::spawn_blocking(move || {
                    serde_json::from_value(args).map_err(io::Error::from)
                        .and_then(|save| session.save(save))
                }).await.map_err(io::Error::other).and_then(|result| result);
                Ok(result.unwrap_or_else(|e| CallToolResult::error(e.to_string())))
            }
        }).build();
    let router = McpRouter::new()
        .server_info("fino-code-playground", env!("CARGO_PKG_VERSION"))
        .tool(search)
        .tool(run)
        .tool(save);
    StdioTransport::new(router).run().await?;
    Ok(())
}

async fn read_stream(stream: impl AsyncRead + Unpin) -> io::Result<String> {
    let mut bytes = Vec::new();
    stream.take(MAX_REPLY + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > MAX_REPLY {
        return Err(io::Error::other("script output exceeds 1 MiB"));
    }
    String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

struct WorkerOutput {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    reply: Vec<u8>,
    machine: Option<String>,
}

async fn capture(mut command: Command, payload: &[u8]) -> io::Result<WorkerOutput> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let errors = child.stderr.take().unwrap();
    let collect = async {
        tokio::try_join!(
            async move { input.write_all(payload).await },
            read_stream(output),
            read_stream(errors),
            child.wait(),
        )
    };
    let ((), stdout, stderr, status) = tokio::time::timeout(Duration::from_secs(30), collect)
        .await
        .map_err(|_| io::Error::other("script timed out"))??;
    Ok(WorkerOutput {
        exit_code: status.code(),
        stdout,
        stderr,
        reply: Vec::new(),
        machine: None,
    })
}

impl Session {
    #[cfg(feature = "smol")]
    fn reserve_vm(&self) -> io::Result<tokio::sync::OwnedSemaphorePermit> {
        self.slots.clone().try_acquire_owned().map_err(|_| {
            io::Error::other("both sandbox slots are busy; retry after a run finishes")
        })
    }

    async fn run(&self, job: Run) -> io::Result<CallToolResult> {
        if job.invoke.is_some() && !job.argv.is_empty() {
            return Err(io::Error::other(
                "module invocations take named args instead of argv",
            ));
        }
        #[cfg(feature = "smol")]
        if let Some(pack) = self.pack.clone() {
            let workspace = self.workspace.clone();
            let permit = self.reserve_vm()?;
            let (job, output) = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let output = packed::run(&pack, &workspace, &job)?;
                Ok::<_, io::Error>((job, output))
            })
            .await
            .map_err(io::Error::other)??;
            return self.finish(job, output);
        }
        if !job.files.is_empty() {
            return Err(io::Error::other(
                "files requires a server configured with --smol-pack",
            ));
        }
        // The server owns the staged source so worker timeouts also clean it up.
        let staged = job
            .invoke
            .as_ref()
            .map(|_| job.language.stage(&self.workspace, &job.source))
            .transpose()?;
        let reply = NamedTempFile::new()?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--code-worker")
            .arg(reply.path())
            .args(staged.iter().map(NamedTempFile::path))
            .current_dir(&self.workspace);
        let mut output = capture(command, &serde_json::to_vec(&job)?).await?;
        reply
            .as_file()
            .take(MAX_REPLY + 1)
            .read_to_end(&mut output.reply)?;
        self.finish(job, output)
    }

    fn finish(&self, job: Run, output: WorkerOutput) -> io::Result<CallToolResult> {
        let mut data =
            json!({"exit_code":output.exit_code, "stdout":output.stdout, "stderr":output.stderr});
        if let Some(machine) = output.machine {
            data["execution"] = json!({"backend":"smol","machine":machine,"network":false});
        }
        if output.reply.is_empty() || output.exit_code.is_none() {
            let mut result = CallToolResult::json(data);
            result.is_error = true;
            return Ok(result);
        }
        if output.reply.len() as u64 > MAX_REPLY {
            return Err(io::Error::other("script result exceeds 1 MiB"));
        }
        let value: Value = serde_json::from_slice(&output.reply)?;
        let mut token = [0u8; 16];
        getrandom::fill(&mut token).map_err(|e| io::Error::other(e.to_string()))?;
        let id = format!("{:032x}", u128::from_be_bytes(token));
        self.runs.lock().unwrap().insert(
            id.clone(),
            Arc::new(Completed {
                language: job.language,
                source: job.source,
                invocation: job
                    .invoke
                    .map(|invoke| Sample::new(invoke.member, &invoke.args, &value)),
            }),
        );
        data["run_id"] = json!(id);
        data["value"] = value;
        Ok(CallToolResult::json(data))
    }

    fn save(&self, save: Save) -> io::Result<CallToolResult> {
        if Path::new(&save.name).file_name() != Some(OsStr::new(&save.name)) {
            return Err(io::Error::other("expected one filename stem"));
        }
        let completed = self
            .runs
            .lock()
            .unwrap()
            .get(&save.run_id)
            .cloned()
            .ok_or_else(|| io::Error::other("unknown run ID in this session"))?;
        let language = completed.language;
        let source = &completed.source;
        match (&completed.invocation, save.publish) {
            (Some(sample), Some(contract)) => {
                let binding = crate::publication::publish(
                    &self.workspace,
                    &save.name,
                    language,
                    source,
                    sample,
                    contract,
                    |path| {
                        #[cfg(feature = "smol")]
                        if let Some(pack) = &self.pack {
                            let _permit = self.reserve_vm()?;
                            return packed::check(pack, &self.workspace, path);
                        }
                        self.aliases.check_file(path).map_err(io::Error::other)
                    },
                )?;
                let path = self.workspace.join(&binding.module);
                return Ok(CallToolResult::json(json!({
                    "path":path, "language":language, "run_id":save.run_id, "binding":binding
                })));
            }
            (Some(_), None) => {
                return Err(io::Error::other("save a module invocation with publish"));
            }
            (None, Some(_)) => {
                return Err(io::Error::other(
                    "publish requires a completed module invocation",
                ));
            }
            (None, None) => {}
        }
        let path = self
            .workspace
            .join(format!("{}.{}", save.name, language.suffix()));
        let mut file = NamedTempFile::new_in(&self.workspace)?;
        if !source.starts_with(SHEBANG) {
            if source.starts_with("#!") {
                return Err(io::Error::other("source already has a different shebang"));
            }
            file.write_all(SHEBANG.as_bytes())?;
        }
        file.write_all(source.as_bytes())?;
        file.as_file()
            .set_permissions(Permissions::from_mode(0o700))?;
        file.persist_noclobber(&path)?;
        Ok(CallToolResult::json(
            json!({"path":path, "language":language, "run_id":save.run_id}),
        ))
    }
}
