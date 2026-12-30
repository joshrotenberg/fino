//! `fino doc`: the module reference from `docs/reference`, embedded in the
//! binary and printed as plain text or JSON.
use std::{error::Error, ffi::OsString, fmt::Write as _, io, io::Write as _};

use serde_json::{Value, json};

const USAGE: &str = "Usage: fino doc [--json] [MODULE | MODULE.NAME]
       fino doc              List the modules
       fino doc fs           Print the page of @fino/fs
       fino doc fs.read      Print one entry
       fino doc --json       Print the functions as JSON, one on each line";
const WIDTH: usize = 80;

const INDEX: &str = include_str!("../../../docs/reference/README.md");
/// One JSON object on each line for every function, value and type.
const RECORDS: &str = include_str!("../../../docs/reference/reference.jsonl");

macro_rules! pages {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../docs/reference/", $name, ".md")))),*]
    };
}

/// Page names and text. A module that `docs/reference/README.md` lists and this
/// table leaves out fails the `reference` test.
const PAGES: &[(&str, &str)] = pages![
    "agent",
    "array",
    "array-sort",
    "base64",
    "context-check",
    "csv",
    "env",
    "env-types",
    "fs",
    "fs-types",
    "fs-walk",
    "fs-watch",
    "gzip",
    "hash",
    "host",
    "http",
    "io",
    "io-types",
    "json",
    "jsonrpc",
    "lua-wrapper-host",
    "lua-wrapper-host-dkjson",
    "lua-wrapper-host-luv",
    "lua-wrapper-host-posix-stdin",
    "lune-fs",
    "lune-process",
    "mcp",
    "path",
    "path-types",
    "process",
    "regex",
    "sqlite",
    "sse",
    "sse-parser",
    "task",
    "task-types",
    "tcp",
    "test",
    "time",
    "toml",
    "yaml",
];

pub(crate) fn run(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    let text = match args {
        [flag] if flag == "--json" => json(None)?,
        [flag, name] if flag == "--json" && !is_flag(name) => json(Some(&name.to_string_lossy()))?,
        [] => list(),
        [flag] if flag == "--help" || flag == "-h" => format!("{USAGE}\n"),
        [name] if !is_flag(name) => find(&name.to_string_lossy())?,
        _ => return Err(USAGE.into()),
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(())
}

fn is_flag(argument: &OsString) -> bool {
    argument.as_encoded_bytes().starts_with(b"-")
}

/// The name and page file of each module in the index, with its summary.
fn modules() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    INDEX.lines().filter_map(|line| {
        let (name, rest) = line.strip_prefix("- [")?.split_once("](")?;
        let (page, summary) = rest.split_once(".md): ")?;
        Some((name, page, summary))
    })
}

fn list() -> String {
    let mut out = String::from("Modules:\n\n");
    let width = modules()
        .map(|(name, _, summary)| {
            if summary.contains(" Exports ") {
                name.len()
            } else {
                0
            }
        })
        .max()
        .unwrap_or(0);
    let mut internal = Vec::new();
    for (name, _, summary) in modules() {
        match summary.split_once(" Exports ") {
            Some((summary, _)) => {
                let _ = writeln!(out, "  {name:width$}  {summary}");
            }
            None => internal.push(name),
        }
    }
    out.push_str("\nInternal and type-only modules:\n\n");
    wrap(&mut out, &internal.join(", "), "  ", "  ");
    out.push_str("\nRun `fino doc fs` for a module and `fino doc fs.read` for one entry.\n");
    out.push_str("`fino doc --json` prints the functions for a program to read.\n");
    out
}

/// The name and page file of the module that a query names.
fn module(query: &str) -> Option<(&'static str, &'static str)> {
    let query = query.strip_prefix("@fino/").unwrap_or(query);
    modules().find_map(|(name, page, _)| (name == query || page == query).then_some((name, page)))
}

fn page(query: &str) -> Option<&'static str> {
    let (_, page) = module(query)?;
    PAGES
        .iter()
        .find_map(|(name, text)| (*name == page).then_some(*text))
}

struct Entry<'a> {
    /// `read`, `Child` or `Child.write`.
    name: String,
    lines: Vec<&'a str>,
}

/// Split a page into its functions, types and type members.
fn entries(page: &str) -> Vec<Entry<'_>> {
    let mut entries: Vec<Entry> = Vec::new();
    // The function or type that following lines belong to.
    let mut section: Option<usize> = None;
    let mut in_type = false;
    let mut in_code = false;
    for line in page.lines() {
        if line.starts_with("```") {
            in_code = !in_code;
        }
        let heading = (!in_code && line.starts_with('#')).then_some(line);
        if let Some(heading) = heading {
            let function = heading
                .strip_prefix("## ")
                .and_then(|heading| heading.split_once('.'))
                .map(|(_, name)| name);
            let ty = heading.strip_prefix("### type ");
            in_type = ty.is_some();
            section = function.or(ty).map(|name| {
                entries.push(Entry {
                    name: name.to_owned(),
                    lines: Vec::new(),
                });
                entries.len() - 1
            });
        }
        let Some(section) = section else { continue };
        entries[section].lines.push(line);
        if in_type
            && !in_code
            && let Some(member) = line.strip_prefix("- `")
        {
            let ty = entries[section].name.clone();
            let member = member.strip_prefix("read ").unwrap_or(member);
            let member = member
                .strip_prefix(ty.as_str())
                .map_or(member, |member| &member[1..]);
            let end = member
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(member.len());
            entries.push(Entry {
                name: format!("{ty}.{}", &member[..end]),
                lines: vec![line],
            });
        }
    }
    entries
}

/// The entry with this name. A type also has the members of the types that its
/// text says it includes.
fn lookup(page: &str, name: &str) -> Option<Vec<String>> {
    fn search<'a>(entries: &'a [Entry<'a>], name: &str) -> Option<&'a Entry<'a>> {
        let named = |name: &str| entries.iter().find(|entry| entry.name == name);
        named(name).or_else(|| {
            let (ty, member) = name.split_once('.')?;
            named(ty)?.lines.iter().find_map(|line| {
                let included = line
                    .strip_prefix("It also has every member of `")?
                    .strip_suffix("`.")?;
                search(entries, &format!("{included}.{member}"))
            })
        })
    }
    let entries = entries(page);
    let entry = search(&entries, name)?;
    Some(entry.lines.iter().map(|line| (*line).to_owned()).collect())
}

fn find(query: &str) -> Result<String, String> {
    if let Some(page) = page(query) {
        return Ok(plain(page.lines()));
    }
    let name = entry_name(query);
    if let Some((module, entry)) = name.split_once('.')
        && let Some(page) = page(module)
        && let Some(lines) = lookup(page, entry)
    {
        return Ok(plain(lines.iter().map(String::as_str)));
    }
    Err(unknown(query))
}

/// `Connection:query` is how a page writes a method.
fn entry_name(query: &str) -> String {
    query
        .strip_prefix("@fino/")
        .unwrap_or(query)
        .replace(':', ".")
}

fn unknown(query: &str) -> String {
    let name = entry_name(query);
    let mut message = format!("no documentation for {query:?}");
    let closest = suggestions(&name);
    if !closest.is_empty() {
        let _ = write!(message, ", closest: {}", closest.join(", "));
    }
    match name
        .split_once('.')
        .filter(|(module, _)| page(module).is_some())
    {
        Some((module, _)) => {
            let _ = write!(message, "\nRun `fino doc {module}` to see its names.");
        }
        None => message.push_str("\nRun `fino doc` to list the modules."),
    }
    message
}

/// The names and summaries of all functions and values or those of one module,
/// or everything about one entry.
fn json(query: Option<&str>) -> Result<String, Box<dyn Error>> {
    let records = RECORDS
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<Vec<Value>, _>>()?;
    let summaries = |prefix: &str| {
        let mut out = String::new();
        for record in &records {
            if record["kind"] != "type" && text(record, "name").starts_with(prefix) {
                let line = json!({"name": record["name"], "summary": record["summary"]});
                let _ = writeln!(out, "{line}");
            }
        }
        out
    };
    let Some(query) = query else {
        return Ok(summaries(""));
    };
    let name = entry_name(query);
    let (start, entry) = match name.split_once('.') {
        Some((module, entry)) => (module, Some(entry)),
        None => (name.as_str(), None),
    };
    let Some((module, _)) = module(start) else {
        return Err(unknown(query).into());
    };
    let lines = summaries(&format!("{module}."));
    if lines.is_empty() {
        return Err(format!(
            "{module} is an internal module without JSON, run `fino doc {module}` to read its page"
        )
        .into());
    }
    let Some(entry) = entry else {
        return Ok(lines);
    };
    match record(&records, &format!("{module}.{entry}")) {
        Some(record) => Ok(format!("{record}\n")),
        None => Err(unknown(query).into()),
    }
}

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap_or_default()
}

/// The record with this name, or the member of a type under its full name.
fn record(records: &[Value], name: &str) -> Option<Value> {
    let named = |name: &str| records.iter().find(|record| text(record, "name") == name);
    if let Some(record) = named(name) {
        return Some(record.clone());
    }
    let (ty, member) = name.rsplit_once('.')?;
    let ty = named(ty)?;
    let own = ty["members"]
        .as_array()
        .and_then(|members| members.iter().find(|record| text(record, "name") == member));
    if let Some(record) = own {
        let mut record = record.clone();
        record["name"] = json!(name);
        return Some(record);
    }
    ty["includes"]
        .as_array()?
        .iter()
        .find_map(|included| self::record(records, &format!("{}.{member}", included.as_str()?)))
}

/// Names within a few edits of `query`, or with the same last part.
fn suggestions(query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let last = |name: &str| name.rsplit('.').next().unwrap_or(name).to_owned();
    let mut found = Vec::new();
    let mut consider = |name: String| {
        let lower = name.to_lowercase();
        let whole = distance(&query, &lower);
        // `read` or `io.exists` should find `fs.read` and other modules' names.
        let part = distance(&last(&query), &last(&lower)) + 1;
        let score = whole.min(part);
        if score <= (query.len() / 4).max(2) {
            found.push((score, name));
        }
    };
    for (module, _, _) in modules() {
        consider(module.to_owned());
        for entry in page(module).map(entries).unwrap_or_default() {
            consider(format!("{module}.{}", entry.name));
        }
    }
    found.sort();
    let best = found.first().map_or(0, |(score, _)| *score);
    found
        .into_iter()
        .take_while(|(score, _)| *score == best)
        .take(5)
        .map(|(_, name)| name)
        .collect()
}

/// Levenshtein distance.
fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in right.iter().enumerate() {
            let substitute = diagonal + usize::from(a != *b);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[right.len()]
}

/// Turn the Markdown that the generator writes into text for a terminal.
fn plain<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut paragraph = String::new();
    let mut in_code = false;
    for line in lines {
        if line.starts_with("```") || line.starts_with("<!--") {
            flush(&mut out, &mut paragraph);
            in_code ^= line.starts_with("```");
        } else if in_code {
            let indent = if line.is_empty() { "" } else { "    " };
            let _ = writeln!(out, "{indent}{line}");
        } else if line.is_empty() {
            flush(&mut out, &mut paragraph);
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
        } else if line.starts_with('#') {
            flush(&mut out, &mut paragraph);
            let text = line.trim_start_matches('#').trim_start();
            let rule = if line.starts_with("### ") { "-" } else { "=" };
            let _ = writeln!(out, "{text}\n{}", rule.repeat(text.len()));
        } else {
            if line.starts_with("- ") {
                flush(&mut out, &mut paragraph);
            }
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(&unlink(line));
        }
    }
    flush(&mut out, &mut paragraph);
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

fn flush(out: &mut String, paragraph: &mut String) {
    let text = std::mem::take(paragraph);
    if !text.is_empty() {
        let next = if text.starts_with("- ") { "  " } else { "" };
        wrap(out, &text, "", next);
    }
}

fn wrap(out: &mut String, text: &str, first: &str, next: &str) {
    let mut line = first.to_owned();
    let mut start = true;
    for word in text.split(' ') {
        if !start && line.len() + 1 + word.len() > WIDTH {
            let _ = writeln!(out, "{line}");
            line = next.to_owned();
            start = true;
        }
        if !start {
            line.push(' ');
        }
        line.push_str(word);
        start = false;
    }
    let _ = writeln!(out, "{line}");
}

/// Replace `[text](target)` with `text`.
fn unlink(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, text, after)) = rest.find("](").and_then(|middle| {
        let open = rest[..middle].rfind('[')?;
        let close = middle + rest[middle..].find(')')?;
        Some((&rest[..open], &rest[open + 1..middle], &rest[close + 1..]))
    }) {
        out.push_str(before);
        out.push_str(text);
        rest = after;
    }
    out + rest
}
