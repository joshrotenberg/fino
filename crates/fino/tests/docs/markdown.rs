//! Enough Markdown to find links, headings, fenced blocks and their comments.
use std::{collections::BTreeSet, fs, path::Path};

pub struct Link {
    pub line: usize,
    pub target: String,
}

/// A fenced block and the comments directly above it.
pub struct Block {
    pub line: usize,
    pub lang: String,
    pub body: String,
    /// Words of `<!-- sample: ... -->`.
    pub options: Vec<(String, String)>,
    /// Text of `<!-- before ... -->`, which runs before the block.
    pub before: String,
}

impl Block {
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.option(name).is_some()
    }
}

pub struct Page {
    pub name: String,
    pub links: Vec<Link>,
    pub anchors: BTreeSet<String>,
    pub blocks: Vec<Block>,
}

/// The heading ID that GitHub and mdBook both produce.
fn slug(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Splits `file=a.luau args="one two" checkout` into names and values.
fn options(text: &str) -> Vec<(String, String)> {
    let mut result = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let end = rest.find([' ', '=']).unwrap_or(rest.len());
        let name = rest[..end].to_owned();
        rest = &rest[end..];
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            if let Some(quoted) = after.strip_prefix('"') {
                let end = quoted
                    .find('"')
                    .expect("a sample value has a closing quote");
                value = quoted[..end].to_owned();
                rest = &quoted[end + 1..];
            } else {
                let end = after.find(' ').unwrap_or(after.len());
                value = after[..end].to_owned();
                rest = &after[end..];
            }
        }
        result.push((name, value));
        rest = rest.trim_start();
    }
    result
}

/// Link targets in one line, outside inline code.
fn line_links(line: &str) -> Vec<String> {
    let mut plain = String::new();
    for (index, part) in line.split('`').enumerate() {
        plain.push_str(if index % 2 == 0 { part } else { "code" });
    }
    let mut targets = Vec::new();
    for (marker, close) in [
        ("](", ')'),
        ("src=\"", '"'),
        ("srcset=\"", '"'),
        ("href=\"", '"'),
    ] {
        for (start, _) in plain.match_indices(marker) {
            let rest = &plain[start + marker.len()..];
            if let Some(end) = rest.find(close) {
                targets.push(rest[..end].to_owned());
            }
        }
    }
    targets
}

impl Page {
    pub fn read(root: &Path, name: &str) -> Self {
        let text = fs::read_to_string(root.join(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .replace("\r\n", "\n");
        let mut page = Self {
            name: name.to_owned(),
            links: Vec::new(),
            anchors: BTreeSet::new(),
            blocks: Vec::new(),
        };
        let mut sample = Vec::new();
        let mut before = String::new();
        let mut lines = text.lines().enumerate();
        while let Some((index, line)) = lines.next() {
            let trimmed = line.trim_start();
            let indent = line.len() - trimmed.len();
            if trimmed.starts_with("```") {
                let ticks = trimmed.len() - trimmed.trim_start_matches('`').len();
                let mut body = String::new();
                for (_, line) in lines.by_ref() {
                    let inner = line.trim();
                    if inner.len() >= ticks && inner.chars().all(|c| c == '`') {
                        break;
                    }
                    let start = indent.min(line.len() - line.trim_start().len());
                    body.push_str(&line[start..]);
                    body.push('\n');
                }
                page.blocks.push(Block {
                    line: index + 1,
                    lang: trimmed[ticks..].trim().to_owned(),
                    body,
                    options: std::mem::take(&mut sample),
                    before: std::mem::take(&mut before),
                });
            } else if let Some(rest) = trimmed.strip_prefix("<!--") {
                let mut comment = rest.to_owned();
                while !comment.contains("-->") {
                    let (_, line) = lines.next().expect("a comment ends");
                    comment.push('\n');
                    comment.push_str(line);
                }
                let comment = comment.split("-->").next().unwrap();
                if let Some(text) = comment.trim().strip_prefix("sample:") {
                    sample = options(text);
                } else if let Some(text) = comment.trim().strip_prefix("before\n") {
                    before = format!("{text}\n");
                }
            } else {
                assert!(
                    trimmed.is_empty() || (sample.is_empty() && before.is_empty()),
                    "{name}:{}: a sample comment needs a fenced block after it",
                    index + 1
                );
                if let Some(heading) = trimmed.strip_prefix('#') {
                    let id = slug(&heading.trim_start_matches('#').trim().replace('`', ""));
                    let mut unique = id.clone();
                    let mut count = 0;
                    while !page.anchors.insert(unique.clone()) {
                        count += 1;
                        unique = format!("{id}-{count}");
                    }
                }
                page.links
                    .extend(line_links(line).into_iter().map(|target| Link {
                        line: index + 1,
                        target,
                    }));
            }
        }
        page
    }
}
