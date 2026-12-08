use std::ops::Range;

use serde::{Deserialize, Serialize};

/// The authored Fino definition for a Luau closure's one-based debug line.
/// Chunks supply their own display path so bundles can relocate freely.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub(crate) struct Definition {
    pub generated_line: usize,
    pub line: usize,
    pub column: usize,
    pub params: String,
    pub return_hint: Option<String>,
    pub doc: Option<String>,
    pub source: String,
}

#[derive(Debug, Default)]
pub struct Generated {
    pub text: String,
    newlines: usize,
    pub(crate) definitions: Vec<Definition>,
    /// UTF-8 byte ranges in emitted Luau and the original Fino source.
    pub spans: Vec<(Range<usize>, Range<usize>)>,
}

impl Generated {
    pub(crate) fn push(&mut self, text: &str, origin: Option<&Range<usize>>) {
        let start = self.text.len();
        self.text.push_str(text);
        self.newlines += text.bytes().filter(|&b| b == b'\n').count();
        if let Some(origin) = origin {
            self.spans.push((start..self.text.len(), origin.clone()));
        }
    }
    pub(crate) fn line(&self) -> usize {
        self.newlines + 1
    }

    /// Index by emitted line minus one. Luau reports lines without columns,
    /// so use the origin of the first non-whitespace token on that line.
    pub(crate) fn runtime_lines(&self, source: &str) -> Vec<usize> {
        let source_lines: Vec<_> = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(offset, _)| offset + 1))
            .collect();
        let mut spans = self.spans.iter().peekable();
        let mut start = 0;
        self.text
            .split_inclusive('\n')
            .map(|line| {
                let trimmed = line.trim_start();
                let token = start + line.len() - trimmed.len();
                start += line.len();
                if trimmed.is_empty() {
                    return 0;
                }
                while spans
                    .peek()
                    .is_some_and(|(emitted, _)| emitted.end <= token)
                {
                    spans.next();
                }
                match spans.peek() {
                    Some((emitted, origin)) if emitted.contains(&token) => {
                        source_lines.partition_point(|&start| start <= origin.start)
                    }
                    _ => 0,
                }
            })
            .collect()
    }

    /// Reload lowers definitions into independent chunks, then selects the
    /// declarations needed to recreate a particular exported closure.
    pub(crate) fn append(&mut self, chunk: Self) {
        let offset = self.text.len();
        let lines = self.newlines;
        self.text.push_str(&chunk.text);
        self.newlines += chunk.newlines;
        self.spans.extend(
            chunk.spans.into_iter().map(|(generated, origin)| {
                (offset + generated.start..offset + generated.end, origin)
            }),
        );
        self.definitions
            .extend(chunk.definitions.into_iter().map(|mut definition| {
                definition.generated_line += lines;
                definition
            }));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) raw: &'a str,
    pub(crate) start: usize,
}

#[derive(Clone)]
pub(crate) struct Reader<'a> {
    pub(crate) source: &'a str,
    pub(crate) pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn error(&self, pos: usize, message: &str) -> String {
        let prefix = &self.source[..pos];
        let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
        let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("{line}:{column}: {message}")
    }

    pub(crate) fn skip_trivia(&mut self) {
        loop {
            let rest = self.source[self.pos..].trim_start();
            self.pos = self.source.len() - rest.len();
            if !rest.starts_with(';') {
                break;
            }
            self.pos += rest.find('\n').unwrap_or(rest.len());
        }
    }

    fn string_len(&self, start: usize) -> Result<usize, String> {
        let mut chars = self.source[start + 1..].char_indices();
        while let Some((offset, ch)) = chars.next() {
            let pos = start + 1 + offset;
            match ch {
                '"' => return Ok(pos + 1 - start),
                '\\' => match chars.next().map(|(_, escape)| escape) {
                    Some('"' | '\\' | 'n' | 'r' | 't') => {}
                    Some(_) => return Err(self.error(pos, "unsupported string escape")),
                    None => return Err(self.error(pos, "unfinished string escape")),
                },
                ch if ch.is_control() => {
                    return Err(self.error(pos, "escape control characters inside strings"));
                }
                _ => {}
            }
        }
        Err(self.error(start, "unterminated string"))
    }

    pub(crate) fn token(&mut self) -> Result<Token<'a>, String> {
        self.skip_trivia();
        let start = self.pos;
        let rest = &self.source[start..];
        let mut chars = rest.char_indices();
        let (_, first) = chars
            .next()
            .ok_or_else(|| self.error(start, "unexpected end of input"))?;
        let len = if "()[]{}".contains(first) {
            1
        } else if first == '"' {
            self.string_len(start)?
        } else {
            rest.find(|ch: char| ch.is_whitespace() || "()[]{};\"".contains(ch))
                .unwrap_or(rest.len())
        };
        self.pos += len;
        Ok(Token {
            raw: &rest[..len],
            start,
        })
    }
}
