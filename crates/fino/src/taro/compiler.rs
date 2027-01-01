// The build script compiles this file as well as the library: it turns the
// Taro libraries into Luau when fino is built.

use mlua::{Function, Lua, Table, Value, chunk::ChunkMode};

/// The modules of the Taro compiler, each after the ones it requires.
pub const MODULES: [&str; 6] = ["reader", "types", "macros", "tags", "signatures", "taro"];

/// The Taro compiler in a VM of its own. Macros run in that VM too.
pub struct Compiler {
    lua: Lua,
    compile: Function,
}

/// The Luau of a Taro file.
pub struct Generated {
    pub luau: String,
    pub map: Map,
}

impl Compiler {
    /// Load the compiler into `lua`. `modules` holds the code of each of
    /// [`MODULES`], in that order.
    pub fn new<'a>(
        lua: Lua,
        mode: ChunkMode,
        modules: impl IntoIterator<Item = &'a [u8]>,
    ) -> mlua::Result<Self> {
        let loaded = lua.create_table()?;
        let required = loaded.clone();
        lua.globals().raw_set(
            "require",
            lua.create_function(move |_, spec: String| required.raw_get::<Table>(spec))?,
        )?;
        for (name, code) in MODULES.into_iter().zip(modules) {
            let module: Table = lua
                .load(code)
                .set_mode(mode)
                .set_name(format!("@taro/{name}.luau"))
                .call(())?;
            loaded.raw_set(format!("./{name}"), module)?;
        }
        let taro: Table = loaded.raw_get("./taro")?;
        let compile = taro.raw_get("compileWithMap")?;
        // Macros have Luau's own globals and nothing else. One file's macros
        // cannot replace a builtin that the compiler or the next file uses.
        for name in ["require", "getfenv", "setfenv"] {
            lua.globals().raw_set(name, Value::Nil)?;
        }
        lua.sandbox(true)?;
        Ok(Self { lua, compile })
    }

    /// Compile a Taro file. `name` is the path that errors start with, and
    /// `plain` maps each name that the file can use without a `require` to its
    /// module. `read_macros` takes the path of an `import-macros` form and the
    /// name of the file with the form. It returns the source and its name.
    pub fn compile(
        &self,
        name: &str,
        source: &str,
        plain: &[(&str, String)],
        read_macros: impl Fn(&str, &str) -> Result<(String, String), String> + 'static,
    ) -> mlua::Result<Generated> {
        let requires = self.lua.create_table()?;
        for (name, module) in plain {
            requires.raw_set(*name, module.as_str())?;
        }
        let read = self
            .lua
            .create_function(move |_, (path, from): (String, String)| {
                Ok(match read_macros(&path, &from) {
                    Ok((source, name)) => (Some(source), name),
                    Err(message) => (None, message),
                })
            })?;
        // The compiler shows the error at the form, so raise the text alone.
        let read_module: Function = self
            .lua
            .load(
                "local read = ...
                return function(path, from)
                    local source, name = read(path, from)
                    if source == nil then error(name, 0) end
                    return source, name
                end",
            )
            .call(read)?;
        let options = self.lua.create_table()?;
        options.raw_set("requires", requires)?;
        options.raw_set("readModule", read_module)?;
        let (luau, map): (String, Table) = self.compile.call((source, name, options))?;
        split_lines(source, &luau, &map.raw_get("lines")?)
    }
}

/// A place in the generated Luau and the place in the Taro file it stands for.
#[derive(Clone, Copy)]
struct Mark {
    /// Byte offset in the generated line.
    column: usize,
    /// Line in the Taro file, from one.
    line: usize,
    /// Byte offset in the Taro file.
    offset: usize,
}

/// Where each part of the generated Luau comes from.
pub struct Map {
    /// Byte offset of each generated line.
    starts: Vec<usize>,
    /// The marks of each generated line, in order.
    marks: Vec<Vec<Mark>>,
}

impl Map {
    /// The offset in the Taro file that an offset in the Luau stands for.
    pub fn source_offset(&self, generated: usize) -> usize {
        let line = self.starts.partition_point(|&start| start <= generated) - 1;
        let column = generated - self.starts[line];
        let marks = &self.marks[line];
        let mark = match marks.iter().rev().find(|mark| mark.column <= column) {
            Some(mark) => Some(mark),
            None => marks
                .first()
                .or_else(|| self.marks[..line].iter().rev().find_map(|line| line.last())),
        };
        mark.map_or(0, |mark| mark.offset)
    }

    /// The Taro line of each generated line.
    pub fn lines(&self) -> Vec<i32> {
        let mut last = 1;
        let mut lines = Vec::with_capacity(self.marks.len());
        for marks in &self.marks {
            lines.push(marks.first().map_or(last, |mark| mark.line as i32));
            last = marks.last().map_or(last, |mark| mark.line as i32);
        }
        lines
    }

    /// The marks as text, one line for each generated line.
    #[allow(
        dead_code,
        reason = "the build script writes the maps of the libraries"
    )]
    pub fn to_text(&self) -> String {
        let line = |marks: &Vec<Mark>| {
            let marks = marks
                .iter()
                .map(|mark| format!("{}:{}:{}", mark.column, mark.line, mark.offset));
            marks.collect::<Vec<_>>().join(" ")
        };
        self.marks.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    /// Read what [`Self::to_text`] wrote for `luau`.
    pub fn from_text(luau: &str, text: &str) -> Option<Self> {
        let mark = |text: &str| {
            let mut numbers = text.split(':').map(|number| number.parse().ok());
            Some(Mark {
                column: numbers.next()??,
                line: numbers.next()??,
                offset: numbers.next()??,
            })
        };
        let marks = text
            .split('\n')
            .map(|line| line.split_ascii_whitespace().map(mark).collect())
            .collect::<Option<Vec<_>>>()?;
        let starts = line_starts(luau);
        (starts.len() == marks.len()).then_some(Self { starts, marks })
    }
}

pub fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

/// Break each generated line where the next part comes from another line of
/// the Taro file. Luau keeps only a line for each instruction, so an error in
/// a form that spans lines would otherwise name its first line.
fn split_lines(source: &str, luau: &str, map: &Table) -> mlua::Result<Generated> {
    let sources = line_starts(source);
    let mut text = String::with_capacity(luau.len() + luau.len() / 8);
    let mut start = 0;
    let mut marks: Vec<Vec<Mark>> = Vec::new();
    for (index, line) in luau.split('\n').enumerate() {
        if index > 0 {
            text.push('\n');
            start = text.len();
        }
        let mut current: Vec<Mark> = Vec::new();
        let mut copied = 0;
        let indent = &line[..line.len() - line.trim_start().len()];
        let entries: Option<Table> = map.raw_get(index + 1)?;
        for entry in entries.iter().flat_map(Table::sequence_values::<Table>) {
            let entry = entry?;
            let at = entry.raw_get::<usize>("column")? - 1;
            let source_line: usize = entry.raw_get("line")?;
            let source_column: usize = entry.raw_get("sourceColumn")?;
            text.push_str(&line[copied..at]);
            copied = at;
            if current.last().is_some_and(|mark| mark.line != source_line) && at < line.len() {
                marks.push(std::mem::take(&mut current));
                text.push('\n');
                start = text.len();
                // Deeper than the statement, as Luau's linter asks. A `;` can
                // move the statement by a column.
                text.push_str(indent);
                text.push_str("\t\t");
            }
            let offset = sources
                .get(source_line - 1)
                .map_or(source.len(), |start| start + source_column - 1);
            current.push(Mark {
                column: text.len() - start,
                line: source_line,
                offset: offset.min(source.len()),
            });
        }
        text.push_str(&line[copied..]);
        marks.push(current);
    }
    Ok(Generated {
        map: Map {
            starts: line_starts(&text),
            marks,
        },
        luau: text,
    })
}
