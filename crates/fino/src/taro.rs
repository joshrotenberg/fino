//! Compile `.taro` files with the vendored Taro compiler.
//!
//! The compiler is plain Luau. It runs in a VM of its own, which a thread makes
//! for its first `.taro` file, so a script without one pays nothing. The macros
//! of a file run in that VM and cannot reach the script or its context.
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::BTreeSet,
    io::{self, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

use mlua::{Error, Function, Lua, LuaString, MultiValue, Table, VmState, chunk::ChunkMode};

use crate::{modules, stdlib};

mod compiler;

use compiler::{Compiler, Generated, Map, line_starts};

/// The modules of the compiler, in the order of [`compiler::MODULES`].
static COMPILER_MODULES: (ChunkMode, [&[u8]; compiler::MODULES.len()]) =
    include!(concat!(env!("OUT_DIR"), "/taro_compiler.rs"));

struct Library {
    /// The name that a file requires.
    spec: &'static str,
    /// The name in errors and bundles.
    path: &'static str,
    source: &'static str,
    /// The Luau that the build compiled from `source`, and its [`Map`].
    luau: &'static str,
    map: &'static str,
    /// What the VM loads in place of `luau`. It is empty where the build could
    /// not compile for the target.
    bytecode: &'static [u8],
}

static LIBRARIES: &[Library] = &include!(concat!(env!("OUT_DIR"), "/taro_libraries.rs"));

/// Libraries of a Taro release that fino does not run, because they use
/// libraries of Lune that fino does not have.
const LUNE_LIBRARIES: [&str; 5] = ["api", "auto", "http", "json", "mcp"];

/// A library that fino ships for Taro files, by its place in [`LIBRARIES`].
#[derive(Clone, Copy, Debug, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct LibraryId(usize);

impl LibraryId {
    pub fn named(spec: &str) -> Option<Self> {
        let at = LIBRARIES.iter().position(|library| library.spec == spec);
        at.map(Self)
    }

    pub fn path(self) -> &'static str {
        LIBRARIES[self.0].path
    }

    pub fn source(self) -> &'static str {
        LIBRARIES[self.0].source
    }

    pub fn bytecode(self) -> Option<&'static [u8]> {
        Some(LIBRARIES[self.0].bytecode).filter(|bytecode| !bytecode.is_empty())
    }

    fn compiled(self) -> Option<Compiled> {
        let Library { luau, map, .. } = LIBRARIES[self.0];
        Some(Compiled {
            luau: Cow::Borrowed(luau),
            map: Map::from_text(luau, map)?,
            macros: Vec::new(),
        })
    }
}

pub(crate) fn is_library_path(spec: &str) -> bool {
    spec.starts_with("@taro/")
}

pub(crate) fn unknown_library(spec: &str) -> String {
    if spec
        .strip_prefix("@taro/")
        .is_some_and(|name| LUNE_LIBRARIES.contains(&name))
    {
        return format!("{spec} needs Lune's libraries and does not run on fino");
    }
    let known: Vec<_> = LIBRARIES.iter().map(|library| library.spec).collect();
    format!(
        "unknown Taro library {spec:?}; fino has {}",
        known.join(", ")
    )
}

/// The Luau of a Taro file, and where it comes from.
pub(crate) struct Compiled {
    pub luau: Cow<'static, str>,
    map: Map,
    /// The files that supplied macros or could have. They are not modules of
    /// the program.
    pub macros: Vec<PathBuf>,
}

impl Compiled {
    /// The offset in the Taro file that an offset in the Luau stands for.
    pub fn source_offset(&self, generated: usize) -> usize {
        self.map.source_offset(generated)
    }

    /// The Taro line of each line of the Luau.
    pub fn lines(&self) -> Vec<i32> {
        self.map.lines()
    }
}

thread_local! {
    static COMPILER: RefCell<Option<Rc<Compiler>>> = const { RefCell::new(None) };
}

/// The Luau of the library that a bundle records under `path`.
pub(crate) fn library_luau(path: &str) -> Option<&'static str> {
    let library = LIBRARIES.iter().find(|library| library.path == path)?;
    Some(library.luau)
}

/// The bytecode of the library that a bundle records under `path`, where `luau`
/// is the text that the build compiled.
pub(crate) fn library_bytecode(path: &str, luau: &str) -> Option<&'static [u8]> {
    let at = LIBRARIES
        .iter()
        .position(|library| library.path == path && library.luau == luau)?;
    LibraryId(at).bytecode()
}

fn compiler() -> mlua::Result<Rc<Compiler>> {
    if let Some(compiler) = COMPILER.with_borrow(Clone::clone) {
        return Ok(compiler);
    }
    let lua = Lua::new();
    // Most files take less time to compile than native code for the compiler.
    stdlib::enable_native_code(&lua, false);
    lua.set_compiler(stdlib::standard_module_compiler());
    lua.set_interrupt(|_| {
        crate::InterruptHandle::check_active()?;
        Ok(VmState::Continue)
    });
    // The output of a command can be data, and a macro is not part of it.
    let tostring: Function = lua.globals().raw_get("tostring")?;
    let print = lua.create_function(move |_, values: MultiValue| {
        let mut line = Vec::new();
        for (index, value) in values.into_iter().enumerate() {
            if index > 0 {
                line.push(b'\t');
            }
            let text: LuaString = tostring.call(value)?;
            line.extend_from_slice(&text.as_bytes());
        }
        line.push(b'\n');
        // Like the output of a script, this does not stop for a closed pipe.
        let _ = io::stderr().lock().write_all(&line);
        Ok(())
    })?;
    lua.globals().raw_set("print", print)?;
    let (mode, modules) = COMPILER_MODULES;
    let compiler = Rc::new(Compiler::new(lua, mode, modules)?);
    COMPILER.set(Some(compiler.clone()));
    Ok(compiler)
}

/// Find the module that an `import-macros` form names. `candidates` gets each
/// file that could be it, also one that is not there.
fn macro_module(
    required: &str,
    from: &str,
    candidates: &mut BTreeSet<PathBuf>,
) -> Result<(String, String), String> {
    if let Some(library) = LibraryId::named(required) {
        return Ok((library.source().to_owned(), required.to_owned()));
    }
    if is_library_path(required) {
        return Err(unknown_library(required));
    }
    if !(required.starts_with("./") || required.starts_with("../")) {
        return Err(format!(
            "import-macros expects a relative path such as ./macros or a library such as @taro/test, got {required}"
        ));
    }
    let base = Path::new(from)
        .parent()
        .unwrap_or(Path::new("."))
        .join(required);
    let mut with_ending = base.clone().into_os_string();
    if base.extension().is_none_or(|extension| extension != "taro") {
        with_ending.push(".taro");
    }
    let paths = [PathBuf::from(with_ending), base.join("init.taro")];
    candidates.extend(paths.iter().cloned());
    for path in paths {
        if path.is_file() {
            let error = |error: std::io::Error| format!("{}: {error}", path.display());
            let path = path.canonicalize().map_err(error)?;
            let source = std::fs::read_to_string(&path).map_err(error)?;
            candidates.insert(path.clone());
            return Ok((source, path.to_string_lossy().into_owned()));
        }
    }
    Err(format!("cannot find the macros of {required}"))
}

/// Compile a library, or the text of a file at `path`.
pub(crate) fn compile(
    library: Option<LibraryId>,
    path: &Path,
    source: &str,
) -> Result<Compiled, String> {
    if let Some(compiled) = library.and_then(LibraryId::compiled) {
        return Ok(compiled);
    }
    let name = path.to_string_lossy();
    let macros = Rc::new(RefCell::new(BTreeSet::new()));
    let read = macros.clone();
    let read_macros =
        move |required: &str, from: &str| macro_module(required, from, &mut read.borrow_mut());
    let plain: Vec<_> = stdlib::PUBLIC_MODULES
        .iter()
        .map(|name| (*name, format!("@fino/{name}")))
        .collect();
    let Generated { luau, map } = compiler()
        .and_then(|compiler| compiler.compile(&name, source, &plain, read_macros))
        .map_err(|error| {
            let message = crate::errors::message(&error);
            located(path, &name, source, &message).unwrap_or(message)
        })?;
    Ok(Compiled {
        luau: Cow::Owned(luau),
        map,
        macros: macros.take().into_iter().collect(),
    })
}

/// Show the source line under a `path:line:column: message` of the compiler.
fn located(path: &Path, name: &str, source: &str, message: &str) -> Option<String> {
    let rest = message.strip_prefix(name)?.strip_prefix(':')?;
    let (line, rest) = rest.split_once(':')?;
    let (column, rest) = rest.split_once(": ")?;
    let line = line.parse::<usize>().ok()?.checked_sub(1)?;
    let offset = line_starts(source).get(line)? + column.parse::<usize>().ok()?.checked_sub(1)?;
    let end = offset
        + source
            .get(offset..)?
            .chars()
            .next()
            .map_or(0, char::len_utf8);
    modules::source_diagnostic(path, source, offset..end, rest)
}

/// The cases that `deftest` of `@taro/test` defined in this VM, in order.
pub(crate) fn defined_tests(lua: &Lua) -> mlua::Result<Vec<(String, Function)>> {
    let library = LibraryId::named("@taro/test").expect("fino ships @taro/test");
    let Some(library) = modules::loaded(lua, &modules::ModuleId::Taro(library))? else {
        return Ok(Vec::new());
    };
    let tests: Table = lua.unpack::<Table>(library)?.raw_get("tests")?;
    tests
        .sequence_values::<Table>()
        .map(|test| {
            let test = test?;
            Ok((test.raw_get("name")?, test.raw_get("test")?))
        })
        .collect()
}

unsafe extern "C-unwind" {
    /// Raises a Luau error when it cannot allocate.
    fn fino_remap_lines(state: *mut mlua::ffi::lua_State, lines: *const i32, count: i32);
}

/// Name the Taro line in a message of Luau's compiler about the generated code,
/// such as one about a limit. The message starts with `chunk:LINE:`. Of a long
/// name, Luau shows `...` and the end.
pub(crate) fn with_taro_line(message: String, chunk: &str, lines: &[i32]) -> String {
    let located = || {
        let is_name = |shown: &str| {
            // The cut can go through a character.
            let end = shown.strip_prefix("...");
            let end = end.map(|end| end.trim_start_matches(char::REPLACEMENT_CHARACTER));
            shown == chunk || end.is_some_and(|end| chunk.ends_with(end))
        };
        let (end, _) = message
            .match_indices(':')
            .find(|(end, _)| is_name(&message[..*end]))?;
        let (line, rest) = message[end + 1..].split_once(':')?;
        let line = lines.get(line.parse::<usize>().ok()?.checked_sub(1)?)?;
        Some(format!("{}:{line}:{rest}", &message[..end]))
    };
    located().unwrap_or(message)
}

/// [`with_taro_line`] for an error from loading a chunk.
pub(crate) fn load_error(error: Error, chunk: &str, lines: &[i32]) -> Error {
    match error {
        Error::SyntaxError {
            message,
            incomplete_input,
        } => Error::SyntaxError {
            message: with_taro_line(message, chunk, lines),
            incomplete_input,
        },
        error => error,
    }
}

/// Make a chunk that was just loaded report the lines of its Taro file. Call
/// this before anything runs the chunk or sets a breakpoint in it.
pub(crate) fn remap(lua: &Lua, function: &Function, lines: &[i32]) -> mlua::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    // SAFETY: the function is a Luau chunk of this VM that has not run, so
    // nothing reads its line table. The call allocates in the VM, which can
    // raise, and holds nothing of Rust's. mlua makes it a protected call.
    unsafe {
        lua.exec_raw::<()>(function.clone(), |state| {
            fino_remap_lines(state, lines.as_ptr(), lines.len() as i32);
            mlua::ffi::lua_settop(state, 0);
        })
    }
}
