use std::{fs, path::PathBuf};

use ::glob::Pattern;
use mlua::{Error, Lua, Table, Value};

use super::{path_error, path_string};

enum Segment {
    Recursive,
    Name(Pattern),
}

fn parse(pattern: &str) -> mlua::Result<Vec<Segment>> {
    let invalid = |message: &str| Error::runtime(format!("fs.glob pattern {pattern:?}: {message}"));
    if pattern.contains('\0') {
        return Err(invalid("contains NUL"));
    }
    let mut segments = Vec::new();
    for part in pattern.split('/') {
        let segment = match part {
            "**" if matches!(segments.last(), Some(Segment::Recursive)) => continue,
            "**" => Segment::Recursive,
            "" | "." | ".." => {
                return Err(invalid("use nonempty relative components separated by /"));
            }
            name => Segment::Name(Pattern::new(name).map_err(|error| invalid(error.msg))?),
        };
        segments.push(segment);
    }
    Ok(segments)
}

// A recursive segment can consume zero components. Keep all positions that
// can match the next entry so each visited directory is read only once.
fn add_positions(segments: &[Segment], mut index: usize, positions: &mut Vec<usize>) {
    positions.push(index);
    while matches!(segments.get(index), Some(Segment::Recursive)) {
        index += 1;
        positions.push(index);
    }
}

fn advance(segments: &[Segment], positions: &[usize], name: &str) -> Vec<usize> {
    let mut next = Vec::new();
    for &index in positions {
        match segments.get(index) {
            Some(Segment::Recursive) => add_positions(segments, index, &mut next),
            Some(Segment::Name(pattern)) if pattern.matches(name) => {
                add_positions(segments, index + 1, &mut next);
            }
            _ => {}
        }
    }
    next.sort_unstable();
    next.dedup();
    next
}

fn matches_file(segments: &[Segment], positions: &[usize], name: &str) -> bool {
    // A file must consume the last segment. For "file/**", the recursive
    // segment can only match entries inside a directory named "file".
    let last = segments.len() - 1;
    positions.binary_search(&last).is_ok()
        && match &segments[last] {
            Segment::Recursive => true,
            Segment::Name(pattern) => pattern.matches(name),
        }
}

pub(super) fn matching_files(
    lua: &Lua,
    (directory, pattern): (Value, Value),
) -> mlua::Result<Table> {
    let directory = path_string(&directory, "fs.glob")?;
    let pattern = path_string(&pattern, "fs.glob pattern")?;
    let segments = parse(&pattern)?;
    let mut initial = Vec::new();
    add_positions(&segments, 0, &mut initial);
    let mut pending = vec![(PathBuf::from(directory.as_ref()), initial)];
    let mut files = Vec::new();
    while let Some((path, positions)) = pending.pop() {
        crate::InterruptHandle::check_cleanup_active()?;
        let failure = |error| path_error("fs.glob", &path.to_string_lossy(), error);
        for entry in fs::read_dir(&path).map_err(failure)? {
            crate::InterruptHandle::check_cleanup_active()?;
            let entry = entry.map_err(failure)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let file_type = entry.file_type().map_err(failure)?;
            if !file_type.is_file() && !file_type.is_dir() {
                continue;
            }
            if file_type.is_dir() {
                let next = advance(&segments, &positions, name);
                if next.first().is_some_and(|&index| index < segments.len()) {
                    pending.push((entry.path(), next));
                }
            } else if matches_file(&segments, &positions, name) {
                files.push(entry.path());
            }
        }
    }
    lua.create_sequence_from(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_recursive_segments_collapse_before_walking() {
        let pattern = format!("{}*.txt", "**/".repeat(20_000));
        let segments = parse(&pattern).unwrap();
        assert!(matches!(
            segments.as_slice(),
            [Segment::Recursive, Segment::Name(_)]
        ));
    }
}
