//! Runs the samples of one page in order, as a reader would.
use std::{
    ffi::OsString,
    fs::{self, File},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::{Block, Page, processes::Sample};

pub enum Outcome {
    /// The commands or the script ran and gave the expected exit status.
    Ran,
    /// The same, with output that the page does not show or compare.
    RanUnseen,
    /// Output compared, data parsed, a script type-checked or source matched.
    Checked,
    Skipped(String),
    Failed(String),
}

const OPTIONS: &[&str] = &[
    "args",
    "background",
    "capture",
    "check",
    "checkout",
    "fails",
    "file",
    "files",
    "log",
    "mcp",
    "name",
    "output",
    "same-directory",
    "skip",
    "source",
    "stderr",
    "transcript",
    "wait",
    "wrap",
];
const LIMIT: Duration = Duration::from_secs(180);
/// The directory that error messages show in place of the temporary one.
const SHOWN: &str = "/home/ada/demo";

/// The stand-in for Cargo that the samples find on `PATH`.
fn stub(root: &Path) -> PathBuf {
    root.join("crates/fino/tests/docs/cargo.luau")
}

/// The Cargo that builds the examples. Cargo sets `CARGO` to its own path when
/// it runs a test. A bare name would find the stand-in, which would then call
/// itself without end, so anything but the path of another file is refused.
pub fn real_cargo(root: &Path, value: Option<OsString>) -> Result<PathBuf, String> {
    let value = value.ok_or("CARGO is not set, so run this test with `cargo test`")?;
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err(format!("CARGO={} is not an absolute path", path.display()));
    }
    let real = path
        .canonicalize()
        .map_err(|error| format!("CARGO={}: {error}", path.display()))?;
    if !real.is_file() || real == stub(root).canonicalize().unwrap() {
        return Err(format!("CARGO={} is not Cargo", path.display()));
    }
    Ok(path)
}

struct Session<'a> {
    root: &'a Path,
    fino: &'a Path,
    cargo: &'a Path,
    base: PathBuf,
    work: PathBuf,
    checkout: Option<PathBuf>,
    stdout: String,
    stderr: String,
    background: Vec<(&'a Block, Sample)>,
}

pub fn run<'p>(
    root: &'p Path,
    fino: &'p Path,
    cargo: &'p Path,
    page: &'p Page,
) -> Vec<(&'p Block, Outcome)> {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let work = base.join("work");
    for name in ["work", "bin", "tmp"] {
        fs::create_dir(base.join(name)).unwrap();
    }
    symlink(fino, base.join("bin/fino")).unwrap();
    symlink(stub(root), base.join("bin/cargo")).unwrap();
    let mut session = Session {
        root,
        fino,
        cargo,
        base,
        work,
        checkout: None,
        stdout: String::new(),
        stderr: String::new(),
        background: Vec::new(),
    };
    let mut outcomes = Vec::new();
    for (index, block) in page.blocks.iter().enumerate() {
        let outcome = match failure_is_shown(block, page.blocks.get(index + 1)) {
            Ok(()) => match session.block(block) {
                Outcome::Ran
                    if !block.has("background")
                        && !session.stdout.is_empty()
                        && !shows_output(page, index) =>
                {
                    Outcome::RanUnseen
                }
                outcome => outcome,
            },
            Err(message) => Outcome::Failed(message),
        };
        outcomes.push((block, outcome));
    }
    for (block, mut sample) in session.background.drain(..) {
        if let Err(message) = sample.interrupt() {
            outcomes.push((block, Outcome::Failed(message)));
        }
    }
    outcomes
}

/// Whether an output block follows, before the next commands or script.
fn shows_output(page: &Page, index: usize) -> bool {
    page.blocks[index + 1..]
        .iter()
        .take_while(|block| block.has("output") || block.has("stderr"))
        .any(|block| block.has("output"))
}

/// Any mistake in a sample can give the exit status that `fails` expects. So
/// only one command may fail, and the page shows what it prints.
fn failure_is_shown(block: &Block, next: Option<&Block>) -> Result<(), String> {
    if !block.has("fails") {
        return Ok(());
    }
    let commands = block.body.replace("\\\n", " ").lines().count();
    if block.lang == "sh" && commands != 1 {
        return Err("a block with fails= has one command, so split it".to_owned());
    }
    if !next.is_some_and(|next| next.has("stderr") || next.has("output")) {
        return Err("a block with fails= needs a stderr or output block after it".to_owned());
    }
    Ok(())
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let destination = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &destination);
        } else {
            fs::copy(entry.path(), destination).unwrap();
        }
    }
}

/// `...` stands for any text, line breaks included.
fn matches(expected: &str, actual: &str) -> bool {
    let parts: Vec<String> = expected
        .trim_end()
        .split("...")
        .map(regex::escape)
        .collect();
    let pattern = format!("^{}$", parts.join("(?s:.*)"));
    regex::Regex::new(&pattern)
        .unwrap()
        .is_match(actual.trim_end())
}

fn wait(sample: &mut Sample) -> Result<ExitStatus, String> {
    let start = Instant::now();
    loop {
        if let Some(status) = sample.child.try_wait().unwrap() {
            return Ok(status);
        }
        if start.elapsed() > LIMIT {
            return Err(format!("still running after {LIMIT:?}"));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wrap(block: &Block) -> String {
    let Some(kind) = block.option("wrap") else {
        return format!("{}{}", block.before, block.body);
    };
    let (open, close) = match kind {
        "ctx" => ("", ""),
        "scope" => (
            "require(\"@fino/task\").scope(ctx, function(scope)\n",
            "end)\n",
        ),
        other => panic!("unknown wrap={other}"),
    };
    format!(
        "--!strict\n--!nolint\n-- fino: script\nlocal ctx = require(\"@fino/host\").arguments(...)\n{open}{}{}{close}",
        block.before, block.body
    )
}

impl<'a> Session<'a> {
    fn checkout(&mut self) -> PathBuf {
        if let Some(checkout) = &self.checkout {
            return checkout.clone();
        }
        // Samples write next to the examples, so those are copies.
        let target = self.base.join("checkout");
        let member = target.join("crates/fino");
        copy_tree(
            &self.root.join("crates/fino/examples"),
            &member.join("examples"),
        );
        copy_tree(&self.root.join("scripts"), &target.join("scripts"));
        for name in ["Cargo.toml", "Cargo.lock", "docs", "release", "README.md"] {
            symlink(self.root.join(name), target.join(name)).unwrap();
        }
        for name in ["Cargo.toml", "src", "stdlib", "tests"] {
            symlink(self.root.join("crates/fino").join(name), member.join(name)).unwrap();
        }
        for profile in ["debug", "release"] {
            let dir = target.join("target").join(profile);
            fs::create_dir_all(&dir).unwrap();
            symlink(self.fino, dir.join("fino")).unwrap();
        }
        self.checkout = Some(target.clone());
        target
    }

    fn shown(&self, text: &str) -> String {
        text.replace("\r\n", "\n")
            .replace(self.work.to_str().unwrap(), SHOWN)
    }

    /// Runs `command` to its end and keeps its output for the next blocks.
    fn finish(&mut self, mut command: Command, expected: i32) -> Result<(), String> {
        let (out, err) = (self.base.join("stdout"), self.base.join("stderr"));
        command
            .stdin(Stdio::null())
            .stdout(File::create(&out).unwrap())
            .stderr(File::create(&err).unwrap());
        let mut sample = Sample::spawn(&mut command).map_err(|error| error.to_string())?;
        let status = wait(&mut sample);
        let left = match status {
            Ok(_) => sample.finished(),
            Err(_) => Ok(()),
        };
        drop(sample);
        let read = |path| String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
        self.stdout = self.shown(&read(&out));
        self.stderr = self.shown(&read(&err));
        let status = status?;
        if status.code() == Some(expected) {
            return left;
        }
        Err(format!(
            "{status}, expected exit status {expected}\nstdout:\n{}\nstderr:\n{}",
            self.stdout, self.stderr
        ))
    }

    fn command(&self, program: &Path) -> Command {
        let path = std::env::var("PATH").unwrap();
        let mut command = Command::new(program);
        command
            .current_dir(&self.work)
            .env(
                "PATH",
                format!("{}:{path}", self.base.join("bin").display()),
            )
            .env("TMPDIR", self.base.join("tmp"))
            .env("FINO_DOCS_CARGO", self.cargo)
            .env("FINO_DOCS_ROOT", self.root);
        command
    }

    fn fino_check(&mut self, block: &Block, name: &str, expected: i32) -> Result<(), String> {
        let mut command = self.command(self.fino);
        if block.has("mcp") {
            command.arg("--mcp");
        }
        command.args(["check", name]);
        self.finish(command, expected)
    }

    /// Variables carry over from the last block, as they do in a terminal.
    fn start(&mut self, block: &Block) -> String {
        let state = self.base.join("state");
        let state = state.display();
        let directory = if block.has("checkout") {
            format!("cd '{}'\n", self.checkout().display())
        } else if block.has("same-directory") {
            "cd \"$docs_directory\"\n".to_owned()
        } else {
            String::new()
        };
        format!("[ ! -e '{state}' ] || . '{state}' 2>/dev/null\n{directory}")
    }

    fn shell(&mut self, block: &'a Block) -> Result<(), String> {
        let fails = block
            .option("fails")
            .map_or(0, |code| code.parse().unwrap());
        let start = self.start(block);
        let state = self.base.join("state");
        let state = state.display();
        let script = format!(
            "{start}trap 'docs_directory=$PWD; declare -p > \"{state}\"' EXIT\nset -eo pipefail\n{}{}",
            block.before, block.body
        );
        let mut command = self.command(Path::new("bash"));
        command.arg("-c").arg(script);
        if !block.has("background") {
            return self.finish(command, fails);
        }
        let log = File::create(self.base.join("log")).unwrap();
        command
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        let sample = Sample::spawn(&mut command).unwrap();
        self.background.push((block, sample));
        if let Some(text) = block.option("wait") {
            self.wait_for_log(|log| log.contains(text))?;
        }
        if let Some((name, pattern)) = block.option("capture").and_then(|c| c.split_once(':')) {
            let pattern = regex::Regex::new(pattern).unwrap();
            self.wait_for_log(|log| pattern.is_match(log))?;
            let log = fs::read_to_string(self.base.join("log")).unwrap();
            let value = pattern.find(&log).unwrap().as_str();
            let state = self.base.join("state");
            let mut variables = fs::read_to_string(&state).unwrap_or_default();
            variables.push_str(&format!("{name}='{value}'\n"));
            fs::write(state, variables).unwrap();
        }
        Ok(())
    }

    fn wait_for_log(&self, ready: impl Fn(&str) -> bool) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let log = fs::read(self.base.join("log")).unwrap_or_default();
            let log = String::from_utf8_lossy(&log).into_owned();
            if ready(&log) {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err(format!("the background output is\n{log}"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Types the lines after `fino=> ` into the prompt and compares the rest.
    fn transcript(&mut self, block: &Block) -> Result<(), String> {
        let mut lines = block.body.lines();
        let command = lines
            .next()
            .and_then(|line| line.strip_prefix("$ "))
            .ok_or("a transcript starts with `$ COMMAND`")?;
        let (mut input, mut expected) = (String::new(), String::new());
        for line in lines {
            if let Some(typed) = line.strip_prefix("fino=> ") {
                input.push_str(typed);
                input.push('\n');
            } else {
                expected.push_str(line);
                expected.push('\n');
            }
        }
        let start = self.start(block);
        fs::write(self.base.join("input"), input).unwrap();
        let mut shell = self.command(Path::new("bash"));
        shell.arg("-c").arg(format!(
            "{start}set -eo pipefail\n{}{command} < '{}'",
            block.before,
            self.base.join("input").display()
        ));
        self.finish(shell, 0)?;
        self.compare(&expected, &self.stdout.clone())
    }

    fn compare(&self, expected: &str, actual: &str) -> Result<(), String> {
        if matches(expected, actual) {
            return Ok(());
        }
        Err(format!("expected\n{expected}\nbut the output is\n{actual}"))
    }

    fn luau(&mut self, block: &Block) -> Result<Outcome, String> {
        let name = match block.option("file") {
            Some(name) => name.to_owned(),
            None => match block.option("name") {
                Some(name) => name.to_owned(),
                None => format!("sample-{}.luau", block.line),
            },
        };
        for path in block.option("files").unwrap_or("").split(',') {
            if let Some(dir) = path.strip_suffix('/') {
                fs::create_dir_all(self.work.join(dir)).unwrap();
            } else if !path.is_empty() {
                fs::write(self.work.join(path), "sample\n").unwrap();
            }
        }
        let path = self.work.join(&name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, wrap(block)).unwrap();
        // `check=1` documents a script that the checker rejects.
        let status = match block.option("check") {
            None | Some("") => 0,
            Some(code) => code.parse().unwrap(),
        };
        self.fino_check(block, &name, status)?;
        if block.has("file") || block.has("check") {
            return Ok(Outcome::Checked);
        }
        let mut command = self.command(self.fino);
        if block.has("mcp") {
            command.arg("--mcp");
        }
        command.arg(&name);
        command.args(block.option("args").unwrap_or("").split_whitespace());
        let fails = block
            .option("fails")
            .map_or(0, |code| code.parse().unwrap());
        self.finish(command, fails)?;
        Ok(Outcome::Ran)
    }

    fn data(&mut self, block: &Block) -> Result<Outcome, String> {
        let parsed = match block.lang.as_str() {
            "toml" => toml::from_str::<toml::Table>(&block.body)
                .map(drop)
                .map_err(|error| error.to_string()),
            "json" => serde_json::from_str::<serde_json::Value>(&block.body)
                .map(drop)
                .map_err(|error| error.to_string()),
            _ => block
                .body
                .lines()
                .try_for_each(|line| serde_json::from_str::<serde_json::Value>(line).map(drop))
                .map_err(|error| error.to_string()),
        };
        parsed?;
        if let Some(name) = block.option("file") {
            let path = self.work.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &block.body).unwrap();
        }
        Ok(Outcome::Checked)
    }

    /// Every line of a Rust sample appears, in order, in a file Cargo compiles.
    fn rust(&self, block: &Block) -> Result<Outcome, String> {
        let source = block.option("source").ok_or("Rust needs source=FILE")?;
        let text = fs::read_to_string(self.root.join(source)).map_err(|e| e.to_string())?;
        let plain = |text: &str| {
            let lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            lines.join("\n")
        };
        if plain(&text).contains(&plain(&block.body)) {
            Ok(Outcome::Checked)
        } else {
            Err(format!("the sample is not in {source}"))
        }
    }

    fn block(&mut self, block: &'a Block) -> Outcome {
        self.attempt(block).unwrap_or_else(Outcome::Failed)
    }

    fn attempt(&mut self, block: &'a Block) -> Result<Outcome, String> {
        if let Some((name, _)) = block
            .options
            .iter()
            .find(|(name, _)| !OPTIONS.contains(&name.as_str()))
        {
            return Err(format!("unknown sample option {name}"));
        }
        if let Some(reason) = block.option("skip") {
            if reason.len() < 15 {
                return Err("skip needs a reason".to_owned());
            }
            return Ok(Outcome::Skipped(reason.to_owned()));
        }
        if block.has("output") {
            self.compare(&block.body, &self.stdout.clone())?;
            return Ok(Outcome::Checked);
        }
        if block.has("stderr") {
            self.compare(&block.body, &self.stderr.clone())?;
            return Ok(Outcome::Checked);
        }
        if block.has("log") {
            self.wait_for_log(|log| log.contains(block.body.trim()))?;
            return Ok(Outcome::Checked);
        }
        if block.has("transcript") {
            self.transcript(block)?;
            return Ok(Outcome::Ran);
        }
        match block.lang.as_str() {
            "luau" => self.luau(block),
            "text" | "sh" | "clojure" if block.has("file") => {
                let path = self.work.join(block.option("file").unwrap());
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, &block.body).unwrap();
                Ok(Outcome::Checked)
            }
            "sh" => {
                self.shell(block)?;
                // The test suite and clippy are their own CI steps, so the
                // stand-in for Cargo only checks that the target exists.
                let only_cargo_checks = block.body.lines().all(|line| {
                    ["cargo test", "cargo clippy", "cargo fmt"]
                        .iter()
                        .any(|command| line.starts_with(command))
                });
                Ok(if only_cargo_checks {
                    Outcome::Checked
                } else {
                    Outcome::Ran
                })
            }
            "json" | "jsonl" | "toml" => self.data(block),
            "rust" => self.rust(block),
            "" => Err("the block has no language".to_owned()),
            other => Err(format!(
                "a {other} block needs a sample comment: output, stderr, log, transcript, file or skip"
            )),
        }
    }
}
