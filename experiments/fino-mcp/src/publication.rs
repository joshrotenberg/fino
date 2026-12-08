use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tempfile::{Builder, NamedTempFile};

use crate::{catalog::Binding, code_mode::Language};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Scalar {
    String,
    Number,
    Boolean,
}

impl Scalar {
    fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Number => "number",
            Self::Boolean => "boolean",
        }
    }

    fn of(value: &Value) -> Option<Self> {
        match value {
            Value::String(_) => Some(Self::String),
            Value::Number(_) => Some(Self::Number),
            Value::Bool(_) => Some(Self::Boolean),
            _ => None,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    description: String,
    inputs: BTreeMap<String, Scalar>,
    returns: Scalar,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    member: String,
    contract: Contract,
}

const MARKER: &str = " fino-publish-v1 ";

impl Manifest {
    fn signature(&self) -> String {
        let fields = self
            .contract
            .inputs
            .iter()
            .map(|(name, ty)| {
                format!(
                    "[{}]: {}",
                    serde_json::Value::String(name.clone()),
                    ty.name()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "(ctx: mcp.Context, args: {{ {fields} }}) -> {}",
            self.contract.returns.name()
        )
    }

    fn binding(&self, filename: &str) -> Binding {
        Binding {
            module: format!("./{filename}"),
            member: self.member.clone(),
            description: self.contract.description.clone(),
            signature: self.signature(),
        }
    }
}

impl Language {
    fn module_extension(self) -> &'static str {
        match self {
            Self::Fino => "clj",
            Self::Luau => "luau",
        }
    }

    pub(super) fn stage(self, dir: &Path, source: &str) -> io::Result<NamedTempFile> {
        let mut file = Builder::new()
            .prefix("fino-module-")
            .suffix(&format!(".{}", self.module_extension()))
            .tempfile_in(dir)?;
        file.write_all(source.as_bytes())?;
        Ok(file)
    }

    fn comment(self) -> &'static str {
        match self {
            Self::Fino => ";",
            Self::Luau => "--",
        }
    }
}

pub(super) struct Sample {
    member: String,
    inputs: Option<BTreeMap<String, Scalar>>,
    returns: Option<Scalar>,
}

impl Sample {
    pub(super) fn new(member: String, args: &Map<String, Value>, result: &Value) -> Self {
        let inputs = args
            .iter()
            .map(|(key, value)| Some((key.clone(), Scalar::of(value)?)))
            .collect();
        Self {
            member,
            inputs,
            returns: Scalar::of(result),
        }
    }
}

pub(super) fn publish(
    directory: &Path,
    name: &str,
    language: Language,
    source: &str,
    sample: &Sample,
    contract: Contract,
    check: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<Binding> {
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || name.is_empty()
    {
        return Err(io::Error::other(
            "expected a tool name using letters, digits, - or _",
        ));
    }
    if contract.description.trim().is_empty() {
        return Err(io::Error::other("expected a nonempty tool description"));
    }
    if sample.returns != Some(contract.returns) || sample.inputs.as_ref() != Some(&contract.inputs)
    {
        return Err(io::Error::other(
            "published contract does not match the completed invocation's arguments and result",
        ));
    }
    // Keep contract field names usable as Luau string literals in the witness.
    if !contract
        .inputs
        .keys()
        .chain(std::iter::once(&sample.member))
        .all(|key| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    {
        return Err(io::Error::other(
            "expected simple argument and member names",
        ));
    }
    let filename = format!("{name}.tool.{}", language.module_extension());
    let manifest = Manifest {
        member: sample.member.clone(),
        contract,
    };
    let mut module = language.stage(directory, source)?;
    write!(module, "\n{}{MARKER}", language.comment())?;
    serde_json::to_writer(&mut module, &manifest)?;
    writeln!(module)?;

    // Check assignment of the actual export to the advertised function type,
    // before making the artifact visible to another MCP session.
    let staged_name = module.path().file_name().unwrap().to_str().unwrap();
    let mut witness = Builder::new().suffix(".luau").tempfile_in(directory)?;
    writeln!(
        witness,
        "--!strict\nlocal mcp = require(\"@fino/mcp\")\nlocal api = require(\"./{staged_name}\")"
    )?;
    writeln!(
        witness,
        "local checked: {} = api[{}]\nreturn checked",
        manifest.signature(),
        serde_json::Value::String(sample.member.clone())
    )?;
    check(witness.path())?;
    module.persist_noclobber(directory.join(&filename))?;
    Ok(manifest.binding(&filename))
}

pub(super) fn bindings(directory: &Path) -> io::Result<Vec<Binding>> {
    let mut bindings = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let language = if name.ends_with(".tool.luau") {
            Language::Luau
        } else if name.ends_with(".tool.clj") {
            Language::Fino
        } else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            continue;
        }
        let source = fs::read_to_string(entry.path())?;
        if source.starts_with("#!") {
            continue;
        }
        if let Some(record) = source
            .lines()
            .next_back()
            .and_then(|line| line.strip_prefix(language.comment())?.strip_prefix(MARKER))
        {
            let manifest: Manifest = serde_json::from_str(record)
                .map_err(|e| io::Error::other(format!("{name}: {e}")))?;
            bindings.push(manifest.binding(&name));
        }
    }
    Ok(bindings)
}
