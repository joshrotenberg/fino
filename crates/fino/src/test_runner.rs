use std::{
    env,
    error::Error,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use fino::{InterruptHandle, Interrupted, mlua};
use serde::Serialize;

use super::{cli_input, cli_repl, project};

const USAGE: &str = "Usage: fino test [PATH] [--filter TEXT] [--json]";
const NO_MATCH_OR_USAGE: u8 = 2;

#[derive(Default)]
struct Options<'a> {
    path: Option<&'a Path>,
    filter: Option<&'a str>,
    json: bool,
}

impl<'a> Options<'a> {
    fn parse(mut args: &'a [OsString]) -> Result<Self, &'static str> {
        let mut options = Self::default();
        while let Some((arg, rest)) = args.split_first() {
            args = rest;
            match arg.to_str() {
                Some("--filter") if options.filter.is_none() => {
                    let Some((value, rest)) = args.split_first() else {
                        return Err("--filter requires text");
                    };
                    options.filter = Some(
                        value
                            .to_str()
                            .filter(|v| !v.is_empty())
                            .ok_or("--filter requires nonempty UTF-8 text")?,
                    );
                    args = rest;
                }
                Some("--json") if !options.json => options.json = true,
                _ if options.path.is_none() && !arg.as_encoded_bytes().starts_with(b"-") => {
                    options.path = Some(Path::new(arg));
                }
                _ => return Err(USAGE),
            }
        }
        Ok(options)
    }
}

#[derive(Default, Serialize)]
struct Report {
    passed: usize,
    failed: usize,
    tests: Vec<TestCase>,
    suite_errors: Vec<SuiteError>,
}

#[derive(Serialize)]
struct TestCase {
    file: String,
    name: String,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Outcome {
    Passed,
    Failed { error: String },
}

#[derive(Serialize)]
struct SuiteError {
    file: String,
    error: String,
}

impl Report {
    fn status(&self) -> ExitCode {
        if self.failed != 0 || !self.suite_errors.is_empty() {
            ExitCode::FAILURE
        } else if self.tests.is_empty() {
            ExitCode::from(NO_MATCH_OR_USAGE)
        } else {
            ExitCode::SUCCESS
        }
    }

    fn write(&self, mut output: impl Write, json: bool) -> Result<(), Box<dyn Error>> {
        if json {
            serde_json::to_writer(&mut output, self)?;
            writeln!(output)?;
        } else {
            for case in &self.tests {
                let file = project::escape_line(&case.file);
                let name = project::escape_line(&case.name);
                match &case.outcome {
                    Outcome::Failed { error } => writeln!(output, "FAIL {file}::{name}\n{error}")?,
                    Outcome::Passed => writeln!(output, "PASS {file}::{name}")?,
                }
            }
            for suite in &self.suite_errors {
                writeln!(
                    output,
                    "ERROR {}\n{}",
                    project::escape_line(&suite.file),
                    suite.error
                )?;
            }
            if self.tests.is_empty() && self.suite_errors.is_empty() {
                writeln!(output, "No tests matched.")?;
            }
            writeln!(
                output,
                "{} passed, {} failed, {} suite errors",
                self.passed,
                self.failed,
                self.suite_errors.len()
            )?;
        }
        output.flush()?;
        Ok(())
    }
}

pub(super) fn run(args: &[OsString], mcp: bool) -> Result<ExitCode, Box<dyn Error>> {
    if matches!(args, [flag] if flag == "-h" || flag == "--help") {
        writeln!(crate::cli_stdout::stdout(), "{USAGE}")?;
        return Ok(ExitCode::SUCCESS);
    }
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(error) => return usage_error(error),
    };
    let cwd = match env::current_dir().and_then(fs::canonicalize) {
        Ok(cwd) => cwd,
        Err(error) => return usage_error(format!("current directory: {error}")),
    };
    let root = match project_root(&cwd) {
        Ok(root) => root,
        Err(error) => return usage_error(error),
    };
    let target = options
        .path
        .map_or_else(|| root.clone(), |path| cwd.join(path));
    let interrupt = super::cli_interrupt()?;
    #[cfg(unix)]
    let output = options
        .json
        .then(super::cli_output::reserve_stdout)
        .transpose()?;
    let paths = match interrupt.run(|| discover(&target, &interrupt)) {
        Ok(paths) => paths,
        Err(error) if error.downcast_ref::<Interrupted>().is_some() => return Err(error.into()),
        Err(error) => return usage_error(error),
    };
    if let Err(error) = env::set_current_dir(&root) {
        return usage_error(format!("{}: {error}", root.display()));
    }
    let report = interrupt.run(|| {
        let mut report = Report::default();
        for path in paths {
            interrupt.check()?;
            let file = report_file(&path, &root);
            let result = run_suite(&path, &file, &options, &interrupt, mcp, &mut report);
            interrupt.check()?;
            if let Err(error) = result {
                report.suite_errors.push(SuiteError {
                    file,
                    error: error.to_string(),
                });
            }
        }
        Ok(report)
    })?;
    #[cfg(unix)]
    if let Some(output) = output {
        report.write(crate::cli_stdout::Output(output), true)?;
        return Ok(report.status());
    }
    report.write(crate::cli_stdout::stdout(), options.json)?;
    Ok(report.status())
}

fn usage_error(error: impl std::fmt::Display) -> Result<ExitCode, Box<dyn Error>> {
    writeln!(io::stderr().lock(), "{error}")?;
    Ok(ExitCode::from(NO_MATCH_OR_USAGE))
}

fn report_file(path: &Path, root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) => relative
            .iter()
            .map(OsStr::to_string_lossy)
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.display().to_string(),
    }
}

fn project_root(cwd: &Path) -> Result<PathBuf, String> {
    let Some(manifest) = project::Project::find_manifest(cwd)? else {
        return Ok(cwd.to_owned());
    };
    let path = manifest
        .canonicalize()
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    Ok(path.parent().expect("manifest has a directory").to_owned())
}

/// `name.test.luau` and `name.test.taro`. Projects made for the `taro` command
/// have `name_test.taro` or `name-test.taro`.
fn is_test_file(name: &[u8]) -> bool {
    let taro = [
        b".test.taro".as_slice(),
        b"_test.taro".as_slice(),
        b"-test.taro".as_slice(),
    ];
    name.ends_with(b".test.luau") || taro.iter().any(|ending| name.ends_with(ending))
}

fn discover(path: &Path, interrupt: &InterruptHandle) -> mlua::Result<Vec<PathBuf>> {
    let error = |error: io::Error| mlua::Error::runtime(format!("{}: {error}", path.display()));
    let path = path.canonicalize().map_err(error)?;
    let kind = path.metadata().map_err(error)?;
    if kind.is_file()
        && path
            .extension()
            .is_some_and(|ext| ext == "luau" || ext == "taro")
    {
        return Ok(vec![path]);
    }
    if !kind.is_dir() {
        return Err(mlua::Error::runtime(format!(
            "{}: expected a directory or a .luau or .taro file",
            path.display()
        )));
    }
    let mut paths = Vec::new();
    let mut pending = vec![path];
    while let Some(directory) = pending.pop() {
        interrupt.check()?;
        let error = |error| mlua::Error::runtime(format!("{}: {error}", directory.display()));
        for entry in fs::read_dir(&directory).map_err(error)? {
            interrupt.check()?;
            let entry = entry.map_err(error)?;
            let kind = entry.file_type().map_err(error)?;
            let name = entry.file_name();
            if kind.is_dir() && name != ".git" {
                pending.push(entry.path());
            } else if kind.is_file() && is_test_file(name.as_encoded_bytes()) {
                let path = entry.path();
                // The Luau that `taro` wrote beside a Taro file is that suite.
                let written = path.extension() == Some(OsStr::new("luau"))
                    && fs::symlink_metadata(path.with_extension("taro"))
                        .is_ok_and(|taro| taro.is_file());
                if !written {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

fn run_suite(
    path: &Path,
    file: &str,
    options: &Options<'_>,
    interrupt: &InterruptHandle,
    mcp: bool,
    report: &mut Report,
) -> Result<(), Box<dyn Error>> {
    super::with_vm(false, interrupt, |lua| {
        fino::use_prebuilt_standard_modules(lua);
        let input = cli_input::Input::new(interrupt.clone());
        let ctx = super::cli_context(lua, interrupt, Some(&input), mcp)?;
        #[cfg(not(unix))]
        if options.json {
            use fino::mlua::{Function, Table};
            cli_repl::install_print_to(lua, || io::stderr().lock())?;
            let output: Table = ctx.raw_get("io")?;
            output.raw_set("write", output.raw_get::<Function>("write_error")?)?;
            output.raw_set(
                "write_line",
                output.raw_get::<Function>("write_error_line")?,
            )?;
        } else {
            cli_repl::install_print(lua)?;
        }
        #[cfg(unix)]
        cli_repl::install_print(lua)?;

        for (name, case) in fino::load_tests(lua, path)? {
            interrupt.check()?;
            if let Some(filter) = options.filter
                && !format!("{file}::{name}").contains(filter)
            {
                continue;
            }
            let mut result = fino::call::<()>(lua, &case, ctx.clone());
            // An exit ends the case that asked for it, whatever its status, and fails it.
            if let Some(exit) = interrupt.take_exit() {
                result = Err(mlua::Error::external(exit));
            }
            interrupt.check()?;
            let outcome = match result {
                Ok(()) => {
                    report.passed += 1;
                    Outcome::Passed
                }
                Err(error) => {
                    report.failed += 1;
                    Outcome::Failed {
                        error: error.to_string(),
                    }
                }
            };
            report.tests.push(TestCase {
                file: file.to_owned(),
                name,
                outcome,
            });
        }
        Ok(())
    })
}
