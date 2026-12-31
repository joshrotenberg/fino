use std::{
    error::Error,
    ffi::OsString,
    fmt,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

use fino::{
    bundle::SourceBundle,
    mlua::{Function, Lua},
};
use rustix::fs::{self, Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Definition, TOOL_DEADLINE, requests_help};

const PUBLISH_USAGE: &str = "Usage: fino --mcp mcp publish [--fs-read] TOOL -o ARTIFACT";
const INSPECT_USAGE: &str = "Usage: fino --mcp mcp inspect ARTIFACT";

const MAGIC: &[u8; 8] = b"FINOMCP\x01";
const HEADER: usize = MAGIC.len() + 4;
const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Capability {
    ReadFile,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    tool: Definition,
    modules: Vec<String>,
    capabilities: Vec<Capability>,
    source_sha256: String,
}

pub(super) struct Artifact {
    bytes: Vec<u8>,
    source_offset: usize,
    manifest: Manifest,
}

impl Artifact {
    pub fn read(path: &Path) -> Result<Self, Box<dyn Error>> {
        let file = File::from(fs::open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )?);
        if !file.metadata()?.is_file() {
            return Err("expected a regular MCP artifact file".into());
        }
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err("MCP artifact exceeds 32 MiB".into());
        }
        let header = bytes
            .get(..HEADER)
            .filter(|header| header.starts_with(MAGIC))
            .ok_or("unrecognized MCP artifact version")?;
        let length = u32::from_le_bytes(header[MAGIC.len()..].try_into()?) as usize;
        let source_offset = HEADER
            .checked_add(length)
            .ok_or("invalid MCP artifact length")?;
        let manifest: Manifest = serde_json::from_slice(
            bytes
                .get(HEADER..source_offset)
                .ok_or("truncated MCP manifest")?,
        )?;
        if manifest.version != 1 || manifest.capabilities.len() > 1 {
            return Err("unsupported MCP artifact manifest".into());
        }
        if manifest.tool.replaced_timeout.is_some() {
            return Err("this MCP artifact records timeout_ms, which was replaced by timeout, in seconds. Change its source and publish it again".into());
        }
        let source = &bytes[source_offset..];
        if checksum(source) != manifest.source_sha256 {
            return Err("MCP artifact source checksum mismatch".into());
        }
        let bundle = SourceBundle::parse(source)?;
        if !bundle
            .module_names()
            .eq(manifest.modules.iter().map(String::as_str))
        {
            return Err("MCP artifact module inventory does not match its source".into());
        }
        Ok(Self {
            bytes,
            source_offset,
            manifest,
        })
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn resolve_root<'a>(
        &self,
        root: Option<&'a Path>,
    ) -> Result<Option<&'a Path>, Box<dyn Error>> {
        if self.manifest.capabilities.contains(&Capability::ReadFile) {
            Ok(Some(root.ok_or(
                "this artifact declares read_file and needs --root DIRECTORY",
            )?))
        } else {
            Ok(None)
        }
    }

    pub fn load(&self, lua: &Lua) -> Result<(Definition, Function), Box<dyn Error>> {
        let entry = SourceBundle::parse(&self.bytes[self.source_offset..])?.load_module(lua)?;
        let (definition, handler) = Definition::read_with_timeout(
            lua,
            &entry.exports,
            self.manifest.tool.timeout.is_some(),
        )?;
        if definition != self.manifest.tool {
            return Err("MCP artifact tool definition does not match its manifest".into());
        }
        Ok((definition, handler))
    }
}

pub(super) fn inspect(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if requests_help(args) {
        writeln!(crate::cli_stdout::stdout(), "{INSPECT_USAGE}")?;
        return Ok(());
    }
    let [artifact] = args else {
        return Err(INSPECT_USAGE.into());
    };
    let artifact = Artifact::read(Path::new(artifact))?;
    let mut output = crate::cli_stdout::stdout();
    serde_json::to_writer_pretty(&mut output, &artifact.manifest)?;
    writeln!(output)?;
    Ok(())
}

#[derive(Debug)]
struct OutputCollision {
    path: PathBuf,
    cause: io::Error,
}

impl fmt::Display for OutputCollision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot publish to {}: {}",
            self.path.display(),
            self.cause
        )
    }
}

impl Error for OutputCollision {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.cause)
    }
}

pub(super) fn run(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if requests_help(args) {
        writeln!(crate::cli_stdout::stdout(), "{PUBLISH_USAGE}")?;
        return Ok(());
    }
    let (capabilities, args) = match args {
        [flag, rest @ ..] if flag == "--fs-read" => (vec![Capability::ReadFile], rest),
        args => (Vec::new(), args),
    };
    let [entry, flag, output] = args else {
        return Err(PUBLISH_USAGE.into());
    };
    if flag != "-o" {
        return Err(PUBLISH_USAGE.into());
    }
    let entry = Path::new(entry);
    let output = Path::new(output);
    fino::check_file(entry)?;
    let compiled = fino::bundle::build(entry, false)?;
    let source = SourceBundle::parse(&compiled.payload)?;
    let modules = source.module_names().map(str::to_owned).collect();
    let lua = Lua::new();
    fino::freeze_builtins(&lua)?;
    fino::shorten_caught_errors(&lua)?;
    let interrupt = super::super::cli_interrupt()?;
    interrupt.install_vm_hook(&lua);
    let entry = interrupt.run_until(Instant::now() + TOOL_DEADLINE, || source.load_module(&lua))?;
    let (tool, _) = Definition::read(&lua, &entry.exports)?;
    tower_mcp::ToolBuilder::try_new(tool.name.clone())?;
    let manifest = Manifest {
        version: 1,
        tool,
        modules,
        capabilities,
        source_sha256: checksum(&compiled.payload),
    };
    let metadata = serde_json::to_vec(&manifest)?;
    if HEADER + metadata.len() + compiled.payload.len() > LIMIT {
        return Err("MCP artifact exceeds 32 MiB".into());
    }

    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut stage = tempfile::NamedTempFile::new_in(parent)?;
    stage.write_all(MAGIC)?;
    stage.write_all(&u32::try_from(metadata.len())?.to_le_bytes())?;
    stage.write_all(&metadata)?;
    stage.write_all(&compiled.payload)?;
    stage.flush()?;
    match stage.persist_noclobber(output) {
        Ok(_) => Ok(()),
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => {
            Err(Box::new(OutputCollision {
                path: output.to_path_buf(),
                cause: err.error,
            }))
        }
        Err(err) => Err(err.into()),
    }
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
