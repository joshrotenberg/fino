//! Relative links, links to this repository on `main`, and heading anchors in
//! every tracked Markdown file resolve.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Repository-relative paths from Git's index. Checking against the index
/// catches a link to an untracked file, and wrong case on a case-insensitive disk.
fn tracked() -> Vec<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root())
        .args(["ls-files", "-z"])
        .output()
        .expect("run git ls-files");
    assert!(
        output.status.success(),
        "git ls-files: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("tracked paths are UTF-8")
        .split_terminator('\0')
        .map(str::to_owned)
        .collect()
}

/// Lines outside fenced code blocks, with their 1-based numbers.
fn prose(text: &str) -> Vec<(usize, &str)> {
    let mut fence: Option<(char, usize)> = None;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start().trim_start_matches("> ");
        let marker = trimmed.chars().next().unwrap_or(' ');
        let length = trimmed.chars().take_while(|c| *c == marker).count();
        let is_fence = matches!(marker, '`' | '~') && length >= 3;
        match fence {
            Some((open, size)) => {
                if is_fence
                    && marker == open
                    && length >= size
                    && trimmed[length..].trim().is_empty()
                {
                    fence = None;
                }
            }
            // An info string with a backtick is an inline code span.
            None if is_fence && !(marker == '`' && trimmed[length..].contains('`')) => {
                fence = Some((marker, length));
            }
            None => lines.push((index + 1, line)),
        }
    }
    lines
}

/// Replace inline code spans with spaces so that code is not read as a link.
fn without_code(line: &str) -> String {
    let mut result = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
        let body = &rest[start + ticks..];
        result.push_str(&rest[..start]);
        let mut from = 0;
        let close = loop {
            let Some(offset) = body[from..].find('`') else {
                break None;
            };
            let at = from + offset;
            let run = body[at..].chars().take_while(|c| *c == '`').count();
            if run == ticks {
                break Some(at);
            }
            from = at + run;
        };
        match close {
            Some(at) => {
                result.push(' ');
                rest = &body[at + ticks..];
            }
            None => {
                result.push_str(&rest[start..start + ticks]);
                rest = body;
            }
        }
    }
    result + rest
}

/// Destinations of inline links, images, reference definitions and HTML attributes.
fn destinations(line: &str) -> Vec<String> {
    let line = without_code(line);
    let mut found = Vec::new();
    for (at, _) in line.match_indices("](") {
        let rest = line[at + 2..].trim_start();
        if let Some(rest) = rest.strip_prefix('<') {
            found.extend(rest.split_once('>').map(|(link, _)| link.to_owned()));
            continue;
        }
        let mut depth = 0;
        let end = rest.find(|c: char| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth < 0 || c.is_whitespace()
        });
        found.push(rest[..end.unwrap_or(rest.len())].to_owned());
    }
    if let Some((label, rest)) = line.trim_start().split_once("]:")
        && label.starts_with('[')
        && !label.starts_with("[^")
        && let Some(link) = rest.split_whitespace().next()
    {
        found.push(link.trim_matches(['<', '>']).to_owned());
    }
    for attribute in ["href=\"", "src=\"", "srcset=\""] {
        for (at, _) in line.match_indices(attribute) {
            let rest = &line[at + attribute.len()..];
            found.extend(rest.split_once('"').map(|(link, _)| link.to_owned()));
        }
    }
    found
}

/// Heading text as displayed: link destinations and emphasis marks removed.
fn heading_text(heading: &str) -> String {
    let mut text = String::new();
    let mut rest = heading;
    while let Some((before, after)) = rest.split_once("](") {
        text.push_str(before);
        rest = after.split_once(')').map_or("", |(_, tail)| tail);
    }
    text.push_str(rest);
    text
}

/// Anchors GitHub gives a document's ATX headings, and explicit HTML ids.
fn anchors(text: &str) -> HashSet<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut result = HashSet::new();
    for (_, line) in prose(text) {
        for attribute in ["id=\"", "name=\""] {
            for (at, _) in line.match_indices(attribute) {
                let rest = &line[at + attribute.len()..];
                result.extend(rest.split_once('"').map(|(id, _)| id.to_owned()));
            }
        }
        let level = line.chars().take_while(|c| *c == '#').count();
        if !(1..=6).contains(&level) || !line[level..].starts_with([' ', '\t']) {
            continue;
        }
        let heading = line[level..].trim().trim_end_matches('#').trim_end();
        let slug: String = heading_text(heading)
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let count = seen.entry(slug.clone()).or_default();
        result.insert(if *count == 0 {
            slug
        } else {
            format!("{slug}-{count}")
        });
        *count += 1;
    }
    result
}

/// Decode `%20` and similar escapes in a destination.
fn decode(link: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = link.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let escape = (byte == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(escape.unwrap_or(byte));
        rest = if escape.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Repository-relative path of a link, or `None` when it leaves the repository.
fn resolve(source: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = source.split('/').collect();
    parts.pop();
    if path.starts_with('/') {
        parts.clear();
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// `/PATH` for a GitHub link to a file or directory of this repository on `main`.
fn on_main(link: &str) -> Option<String> {
    let rest = [
        "https://github.com/fino-run/fino/",
        "https://github.com/joshrotenberg/fino/",
    ]
    .iter()
    .find_map(|repository| link.strip_prefix(repository))?;
    ["blob/main/", "tree/main/", "raw/main/"]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix))
        .map(|path| format!("/{path}"))
}

fn external(link: &str) -> bool {
    link.starts_with("//")
        || link.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

/// Why each dead link in `documents` is dead. `files` holds every tracked path.
fn dead_links(files: &[String], documents: &BTreeMap<String, String>) -> Vec<String> {
    let mut paths: HashSet<&str> = HashSet::from([""]);
    for file in files {
        paths.insert(file);
        paths.extend(file.match_indices('/').map(|(at, _)| &file[..at]));
    }
    let anchors: HashMap<&str, HashSet<String>> = documents
        .iter()
        .map(|(path, text)| (path.as_str(), anchors(text)))
        .collect();
    let mut dead = Vec::new();
    for (source, text) in documents {
        for (number, line) in prose(text) {
            for link in destinations(line) {
                let local = on_main(&link).unwrap_or_else(|| link.clone());
                if external(&local) {
                    continue;
                }
                let (path, fragment) = local.split_once('#').unwrap_or((&local, ""));
                let target = if path.is_empty() {
                    Some(source.clone())
                } else {
                    resolve(source, &decode(path))
                };
                let problem = match target {
                    Some(target) if paths.contains(target.as_str()) => {
                        match anchors.get(target.as_str()) {
                            Some(known)
                                if !fragment.is_empty() && !known.contains(&decode(fragment)) =>
                            {
                                "no such heading"
                            }
                            _ => continue,
                        }
                    }
                    _ => "not a tracked file or directory",
                };
                dead.push(format!("{source}:{number}: {link}: {problem}"));
            }
        }
    }
    dead
}

#[test]
fn relative_markdown_links_resolve() {
    let files = tracked();
    let documents: BTreeMap<String, String> = files
        .iter()
        .filter(|path| path.ends_with(".md"))
        .map(|path| {
            let text = fs::read_to_string(root().join(path))
                .unwrap_or_else(|error| panic!("{path}: {error}"));
            (path.clone(), text)
        })
        .collect();
    assert!(documents.contains_key("README.md"));
    let dead = dead_links(&files, &documents);
    assert!(
        dead.is_empty(),
        "{} dead links (run `git add` first if the target is new):\n{}",
        dead.len(),
        dead.join("\n")
    );
}

#[test]
fn dead_links_are_reported() {
    let files = ["README.md", "docs/a.md", "docs/my file.md", "src/x.rs"].map(str::to_owned);
    let readme = "# Top\n[ok](docs/a.md) [ok](docs) [ok](src/x.rs#L3) [ok](#top)\n\
        [ok](docs/my%20file.md) [ok](<docs/my file.md> \"title\") `[code](gone.md)`\n\
        ```md\n[code](gone.md)\n# Hidden\n```\n[web](https://example.com/gone.md)\n\
        [file](docs/gone.md) [case](docs/A.md) [hidden](#hidden)\n\
        [heading](docs/a.md#gone) ![image](gone.png)\n[ref]: gone-ref.md\n\
        <img src=\"gone.svg\">\n[outside](../gone.md)\n\
        [ok](https://github.com/joshrotenberg/fino/blob/main/docs/a.md#twice)\n\
        [main](https://github.com/joshrotenberg/fino/blob/main/docs/gone.md)\n\
        [ok](https://github.com/fino-run/fino/blob/main/docs/a.md#twice)\n\
        [main](https://github.com/fino-run/fino/blob/main/docs/gone.md)\n";
    let page = "## `fs.read` & [Write](x) it\n## Twice\n## Twice\n\
        [ok](#fsread--write-it) [ok](#twice-1) [ok](../README.md#top)\n[dead](#twice-2)\n";
    let documents = BTreeMap::from([
        ("README.md".to_owned(), readme.to_owned()),
        ("docs/a.md".to_owned(), page.to_owned()),
    ]);
    let missing = "not a tracked file or directory";
    assert_eq!(
        dead_links(&files, &documents),
        [
            format!("README.md:9: docs/gone.md: {missing}"),
            format!("README.md:9: docs/A.md: {missing}"),
            "README.md:9: #hidden: no such heading".to_owned(),
            "README.md:10: docs/a.md#gone: no such heading".to_owned(),
            format!("README.md:10: gone.png: {missing}"),
            format!("README.md:11: gone-ref.md: {missing}"),
            format!("README.md:12: gone.svg: {missing}"),
            format!("README.md:13: ../gone.md: {missing}"),
            format!(
                "README.md:15: https://github.com/joshrotenberg/fino/blob/main/docs/gone.md: {missing}"
            ),
            format!(
                "README.md:17: https://github.com/fino-run/fino/blob/main/docs/gone.md: {missing}"
            ),
            format!("docs/a.md:1: x: {missing}"),
            "docs/a.md:5: #twice-2: no such heading".to_owned(),
        ]
    );
}
