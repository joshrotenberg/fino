use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use fino::ModuleAliases;
use mlua::{Function, Lua, Table};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_mcp::{CallToolResult, Tool, ToolBuilder, extract::RawArgs};

// Built-in modules share aliases between the VM and checker.
const MODULES: &[(&str, &str)] = &[("@playground/file-summary", "scripts/summary-cli.luau")];

pub(super) fn register(aliases: &mut ModuleAliases) -> Result<(), String> {
    for &(alias, path) in MODULES {
        aliases.register(alias, &Path::new(crate::RESOURCE_ROOT).join(path))?;
    }
    Ok(())
}

#[derive(Serialize)]
pub(super) struct Binding {
    pub module: String,
    pub member: String,
    pub description: String,
    pub signature: String,
}

fn bindings(aliases: &ModuleAliases) -> mlua::Result<Vec<Binding>> {
    let lua = Lua::new();
    aliases.install(&lua)?;
    let mut bindings = Vec::new();
    for &(module, path) in MODULES {
        let exports = fino::load_module(&lua, &Path::new(crate::RESOURCE_ROOT).join(path))?;
        let discovery: Table = exports.raw_get("discovery")?;
        for pair in discovery.pairs::<String, Table>() {
            let (member, metadata) = pair?;
            let _: Function = exports.raw_get(member.as_str())?;
            bindings.push(Binding {
                module: module.to_owned(),
                member,
                description: metadata.raw_get("description")?,
                signature: metadata.raw_get("signature")?,
            });
        }
    }
    Ok(bindings)
}

fn keywords(text: &str) -> BTreeSet<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .filter(|word| {
            !matches!(
                word.as_str(),
                "a" | "an" | "and" | "are" | "for" | "in" | "of" | "or" | "the" | "to"
            )
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
}

fn search<'a>(bindings: impl Iterator<Item = &'a Binding>, query: &str) -> Vec<&'a Binding> {
    let query = keywords(query);
    let mut ranked = Vec::new();
    for binding in bindings {
        let terms = keywords(&format!(
            "{} {} {}",
            binding.module, binding.member, binding.description
        ));
        let score = terms.intersection(&query).count();
        if score > 0 {
            ranked.push((std::cmp::Reverse(score), binding));
        }
    }
    ranked
        .sort_by_key(|(score, binding)| (*score, binding.module.as_str(), binding.member.as_str()));
    ranked.into_iter().map(|(_, binding)| binding).collect()
}

pub(super) fn search_tool(aliases: &ModuleAliases, workspace: PathBuf) -> mlua::Result<Tool> {
    let builtins: std::sync::Arc<[Binding]> = bindings(aliases)?.into();
    Ok(ToolBuilder::new("search")
        .description("Find callable bindings by keywords in the module, member or description. Require the returned module and call its member using the typed signature. Both languages can use the binding.")
        .input_schema(json!({
            "type":"object", "required":["query"], "additionalProperties":false,
            "properties":{"query":{"type":"string","minLength":1}}
        }))
        .output_schema(json!({
            "type":"object", "required":["matches"], "properties":{"matches":{
                "type":"array", "items":{"type":"object", "required":["module","member","description","signature"],
                "properties":{"module":{"type":"string"}, "member":{"type":"string"},
                              "description":{"type":"string"}, "signature":{"type":"string"}}}
            }}
        }))
        .read_only_safe()
        .extractor_handler((), move |RawArgs(args): RawArgs| {
            let result = match serde_json::from_value::<Search>(args) {
                Err(e) => CallToolResult::error(e.to_string()),
                Ok(request) => match crate::publication::bindings(&workspace) {
                    Ok(published) => CallToolResult::json(json!({"matches": search(builtins.iter().chain(&published), &request.query)})),
                    Err(e) => CallToolResult::error(e.to_string()),
                },
            };
            async move { Ok(result) }
        }).build())
}
