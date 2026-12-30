//! Runs every cookbook script against its manifest. The manifest format is described in `examples/cookbook/cases/README.md`.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Deserialize;
use socket2::{Domain, Socket, Type};

use super::http::{self, Request, Route, Server};

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const PLATFORMS: [&str; 3] = ["linux", "macos", "windows"];
/// Scripts that may leave out both Linux and macOS, where the required CI jobs run.
/// A name goes here only after a review of why the script needs Windows.
const WINDOWS_ONLY: &[&str] = &[];
/// How long the output of a finished program may stay open.
const OUTPUT_GRACE: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    /// The section of the README. `scripts/cookbook-index.luau` reads it.
    #[serde(rename = "job")]
    _job: String,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    commands: Vec<String>,
    platforms: Option<Vec<String>>,
    /// Why no case can fail. Required when no case has a nonzero status.
    never_fails: Option<String>,
    /// Arguments before the case arguments. The default is the script itself.
    command: Option<Vec<String>>,
    #[serde(default, rename = "case")]
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    platforms: Option<Vec<String>>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    stdin: Content,
    #[serde(default)]
    files: BTreeMap<String, Content>,
    #[serde(default)]
    modified: BTreeMap<String, String>,
    #[serde(default)]
    stubs: BTreeMap<String, String>,
    #[serde(default)]
    setup: Vec<Vec<String>>,
    #[serde(default)]
    http: Vec<Route>,
    #[serde(default)]
    client: Vec<Request>,
    #[serde(default)]
    stop: bool,
    #[serde(default = "default_timeout")]
    timeout_s: u64,

    #[serde(default)]
    status: i32,
    stdout: Option<Content>,
    stdout_json: Option<String>,
    stdout_matches: Option<String>,
    stderr: Option<String>,
    stderr_contains: Option<String>,
    #[serde(default)]
    after: BTreeMap<String, Content>,
    #[serde(default)]
    after_links: BTreeMap<String, String>,
    #[serde(default)]
    gone: Vec<String>,
    #[serde(default)]
    changed: Vec<String>,
    verify: Option<Verify>,
}

/// A command that looks at the result after the run.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verify {
    run: Vec<String>,
    #[serde(default)]
    stdout: Content,
}

fn default_timeout() -> u64 {
    60
}

/// Text with placeholders, exact bytes, a repeated string, or a list of these.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Content {
    Text(String),
    Base64 { base64: String },
    Repeat { repeat: String, times: usize },
    Parts(Vec<Content>),
}

impl Default for Content {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl Content {
    pub fn bytes(&self, expand: &dyn Fn(&str) -> String) -> Result<Vec<u8>, String> {
        match self {
            Self::Text(text) => Ok(expand(text).into_bytes()),
            Self::Base64 { base64 } => base64::engine::general_purpose::STANDARD
                .decode(base64)
                .map_err(|error| format!("invalid base64 in the manifest: {error}")),
            Self::Repeat { repeat, times } => Ok(expand(repeat).repeat(*times).into_bytes()),
            Self::Parts(parts) => {
                let parts: Result<Vec<_>, _> =
                    parts.iter().map(|part| part.bytes(expand)).collect();
                Ok(parts?.concat())
            }
        }
    }
}

struct Script {
    name: String,
    path: PathBuf,
    manifest: Manifest,
}

/// What a run of the suite found.
#[derive(Default)]
pub struct Report {
    pub failures: Vec<String>,
    pub summary: String,
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn stems(dir: &Path, extension: &str) -> Result<BTreeSet<String>, String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut found = BTreeSet::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().is_some_and(|value| value == extension) {
            found.insert(path.file_stem().unwrap().to_string_lossy().into_owned());
        }
    }
    Ok(found)
}

fn supports(platforms: Option<&Vec<String>>, platform: &str) -> bool {
    platforms.is_none_or(|names| names.iter().any(|name| name == platform))
}

/// A stub is one file in the stub directory, so its name has no directory part.
fn is_file_name(name: &str) -> bool {
    !["", ".", ".."].contains(&name) && !name.contains(['/', '\\', ':'])
}

fn validate(script: &str, manifest: &Manifest) -> Result<(), String> {
    for feature in &manifest.features {
        if !["mcp", "sqlite"].contains(&feature.as_str()) {
            return Err(format!("unknown feature {feature:?}"));
        }
    }
    let lists = manifest.cases.iter().map(|case| &case.platforms);
    for name in lists.chain([&manifest.platforms]).flatten().flatten() {
        if !PLATFORMS.contains(&name.as_str()) {
            return Err(format!("unknown platform {name:?}"));
        }
    }
    if manifest.cases.is_empty() {
        return Err("there is no case".into());
    }
    if let Some(names) = &manifest.platforms {
        if names.is_empty() {
            return Err("platforms is empty, so no case would run".into());
        }
        if !names.iter().any(|name| name == "linux" || name == "macos")
            && !WINDOWS_ONLY.contains(&script)
        {
            return Err(
                "platforms needs linux or macos, because the required CI jobs run there".into(),
            );
        }
    }
    let mut names = BTreeSet::new();
    for case in &manifest.cases {
        let fail = |message: &str| Err(format!("case {:?}: {message}", case.name));
        if !names.insert(&case.name) {
            return fail("another case has the same name");
        }
        if case.platforms.as_ref().is_some_and(Vec::is_empty) {
            return fail("platforms is empty, so the case would never run");
        }
        if let Some(name) = case.stubs.keys().find(|name| !is_file_name(name)) {
            return fail(&format!("the stub name {name:?} is not a plain file name"));
        }
        if let Some(name) = case.changed.iter().find(|name| {
            case.after.contains_key(*name)
                || case.after_links.contains_key(*name)
                || case.gone.contains(name)
        }) {
            return fail(&format!(
                "{name:?} is in changed and also in after, after_links or gone"
            ));
        }
        if case
            .verify
            .as_ref()
            .is_some_and(|verify| verify.run.is_empty())
        {
            return fail("verify needs a command in run");
        }
        let outputs = [
            case.stdout.is_some(),
            case.stdout_json.is_some(),
            case.stdout_matches.is_some(),
        ];
        if outputs.iter().filter(|given| **given).count() > 1 {
            return fail("give only one of stdout, stdout_json and stdout_matches");
        }
        if case.stderr.is_some() && case.stderr_contains.is_some() {
            return fail("give only one of stderr and stderr_contains");
        }
        if case.status != 0
            && case.stderr.is_none()
            && case.stderr_contains.as_deref().unwrap_or("").is_empty()
        {
            return fail("a case with a nonzero status needs stderr or stderr_contains");
        }
        if case.stop && case.client.is_empty() {
            return fail("stop needs client requests");
        }
    }
    for platform in PLATFORMS {
        if !supports(manifest.platforms.as_ref(), platform) {
            continue;
        }
        let mut cases = manifest
            .cases
            .iter()
            .filter(|case| supports(case.platforms.as_ref(), platform));
        if !cases.clone().any(|case| case.status == 0) {
            return Err(format!("no success case runs on {platform}"));
        }
        if manifest.never_fails.is_none() && !cases.any(|case| case.status != 0) {
            return Err(format!(
                "no failure case runs on {platform} (add one, or say why in never_fails)"
            ));
        }
    }
    if manifest.never_fails.is_some() && manifest.cases.iter().any(|case| case.status != 0) {
        return Err("never_fails is set, but a case has a nonzero status".into());
    }
    Ok(())
}

fn load(root: &Path, name: &str) -> Result<Script, String> {
    let path = root.join(name).with_extension("luau");
    if read(&path)?.lines().next() != Some("--!strict") {
        return Err("the first line must be --!strict".into());
    }
    let source = root.join("cases").join(name).with_extension("toml");
    if !source.is_file() {
        return Err(format!("no manifest: add cases/{name}.toml"));
    }
    let manifest: Manifest =
        toml::from_str(&read(&source)?).map_err(|error| format!("cases/{name}.toml: {error}"))?;
    validate(name, &manifest).map_err(|error| format!("cases/{name}.toml: {error}"))?;
    Ok(Script {
        name: name.to_owned(),
        path,
        manifest,
    })
}

/// Loads every script in `root`, or only those whose names are listed in `only`.
fn discover(root: &Path, only: Option<&str>) -> Result<(Vec<Script>, Vec<String>), String> {
    let mut names = stems(root, "luau")?;
    let mut failures = Vec::new();
    if let Some(only) = only {
        let wanted: BTreeSet<String> = only.split(',').map(|name| name.trim().into()).collect();
        for missing in wanted.difference(&names) {
            failures.push(format!("{missing}: no such script"));
        }
        names = names.intersection(&wanted).cloned().collect();
    } else {
        for orphan in stems(&root.join("cases"), "toml")?.difference(&names) {
            failures.push(format!(
                "cases/{orphan}.toml: there is no {orphan}.luau for it"
            ));
        }
    }
    let mut scripts = Vec::new();
    for name in names {
        match load(root, &name) {
            Ok(script) => scripts.push(script),
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    Ok((scripts, failures))
}

fn feature_enabled(name: &str) -> bool {
    (name == "mcp" && cfg!(feature = "mcp")) || (name == "sqlite" && cfg!(feature = "sqlite"))
}

fn on_path(name: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .any(|dir| dir.join(name).is_file() || dir.join(format!("{name}.exe")).is_file())
}

/// Checks and runs the scripts in `root` and collects every failure.
pub fn run(root: &Path, only: Option<&str>) -> Report {
    let (scripts, mut failures) = match discover(root, only) {
        Ok(found) => found,
        Err(error) => {
            return Report {
                failures: vec![error],
                ..Report::default()
            };
        }
    };
    let platform = std::env::consts::OS;
    let mut work: Vec<(&Script, Option<&Case>)> = Vec::new();
    let mut skipped = Vec::new();
    for script in &scripts {
        let manifest = &script.manifest;
        if let Some(feature) = manifest.features.iter().find(|name| !feature_enabled(name)) {
            skipped.push(format!("{} (needs feature {feature})", script.name));
            continue;
        }
        work.push((script, None));
        if !supports(manifest.platforms.as_ref(), platform) {
            skipped.push(format!("{} (not for {platform})", script.name));
            continue;
        }
        if let Some(command) = manifest.commands.iter().find(|name| !on_path(name)) {
            failures.push(format!("{}: {command} is not on PATH", script.name));
            continue;
        }
        for case in &manifest.cases {
            if supports(case.platforms.as_ref(), platform) {
                work.push((script, Some(case)));
            } else {
                skipped.push(format!(
                    "{} / {} (not for {platform})",
                    script.name, case.name
                ));
            }
        }
    }

    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let workers = thread::available_parallelism()
        .map_or(2, usize::from)
        .min(8);
    let started = Instant::now();
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((script, case)) = work.get(index) else {
                        break;
                    };
                    let result = match case {
                        None => check(script),
                        Some(case) => run_case(root, script, case),
                    };
                    if let Err(error) = result {
                        let label = case.map_or("fino check", |case| case.name.as_str());
                        let failure = format!("{} / {label}:\n{}", script.name, error.trim_end());
                        found.lock().unwrap().push((index, failure));
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    failures.extend(found.into_iter().map(|(_, failure)| failure));

    let (mut lines, mut contexts) = (0, 0);
    for script in &scripts {
        let source = fs::read_to_string(&script.path).unwrap_or_default();
        lines += source.lines().count();
        contexts += count_word(&source, "ctx");
    }
    let mut summary = format!(
        "{} scripts, {} cases run in {:.1} s, {lines} lines, {contexts} uses of ctx",
        scripts.len(),
        work.iter().filter(|(_, case)| case.is_some()).count(),
        started.elapsed().as_secs_f64(),
    );
    for name in skipped {
        write!(summary, "\nskipped {name}").unwrap();
    }
    Report { failures, summary }
}

fn count_word(source: &str, word: &str) -> usize {
    source
        .split(|character: char| !character.is_alphanumeric() && character != '_')
        .filter(|token| *token == word)
        .count()
}

fn check(script: &Script) -> Result<(), String> {
    let mut command = Command::new(FINO);
    if script.manifest.features.iter().any(|name| name == "mcp") {
        command.arg("--mcp");
    }
    let output = command
        .arg("check")
        .arg(&script.path)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "the strict checker rejected the script\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

#[derive(Clone, PartialEq)]
enum Entry {
    Directory,
    File(Vec<u8>),
    Link(String),
}

/// Reads everything below `dir` except Git's own files.
fn snapshot(dir: &Path) -> Result<BTreeMap<String, Entry>, String> {
    fn visit(dir: &Path, prefix: &str, found: &mut BTreeMap<String, Entry>) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let path = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                let target = fs::read_link(entry.path())?;
                found.insert(path, Entry::Link(target.to_string_lossy().into_owned()));
            } else if kind.is_dir() {
                visit(&entry.path(), &format!("{path}/"), found)?;
                found.insert(path, Entry::Directory);
            } else {
                found.insert(path, Entry::File(fs::read(entry.path())?));
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    visit(dir, "", &mut found)
        .map_err(|error| format!("cannot read the work directory: {error}"))?;
    Ok(found)
}

struct Place {
    root: PathBuf,
    script: PathBuf,
    work: PathBuf,
    home: PathBuf,
    stubs: PathBuf,
    http: String,
    closed: OnceCell<u16>,
    stalled: OnceCell<Stalled>,
}

/// A port that never completes a connection, because its queue is full.
struct Stalled {
    listener: Socket,
    _queue: Vec<TcpStream>,
}

impl Stalled {
    fn new() -> std::io::Result<Self> {
        let listener = Socket::new(Domain::IPV4, Type::STREAM, None)?;
        listener.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())?;
        listener.listen(1)?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port_of(&listener)));
        let mut queue = Vec::new();
        while queue.len() < 16 {
            match TcpStream::connect_timeout(&address, Duration::from_millis(200)) {
                Ok(stream) => queue.push(stream),
                Err(_) => break,
            }
        }
        Ok(Self {
            listener,
            _queue: queue,
        })
    }
}

/// The first of `ports` on this machine that refuses a connection.
///
/// The ports from 1 are safe to use without holding them. No system hands out a port
/// below 1024 by itself, a program needs special rights to listen on one on Linux and
/// macOS, and the services registered for the first few are long out of use. A socket
/// that is bound but does not listen would hold a port, but macOS does not answer a
/// connection to it. An unused port from the system can go to another program at once.
pub fn closed_port(ports: impl IntoIterator<Item = u16>) -> Option<u16> {
    // Windows tries a refused connection again for about two seconds.
    const LIMIT: Duration = Duration::from_secs(5);
    ports.into_iter().find(|&port| {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        TcpStream::connect_timeout(&address, LIMIT)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused)
    })
}

fn port_of(socket: &Socket) -> u16 {
    let address = socket.local_addr().expect("the socket is bound");
    address.as_socket().expect("an IPv4 address").port()
}

impl Place {
    fn expand(&self, text: &str) -> String {
        let port = self.http.rsplit(':').next().unwrap();
        let mut text = text.to_owned();
        if text.contains("{stalled_port}") {
            let stalled = self
                .stalled
                .get_or_init(|| Stalled::new().expect("a local port"));
            text = text.replace("{stalled_port}", &port_of(&stalled.listener).to_string());
        }
        if text.contains("{closed_port}") {
            let port = self
                .closed
                .get_or_init(|| closed_port(1..=6).expect("a port that refuses connections"));
            text = text.replace("{closed_port}", &port.to_string());
        }
        text.replace("{dir}", &self.work.to_string_lossy())
            .replace("{script}", &self.script.to_string_lossy())
            .replace("{cookbook}", &self.root.to_string_lossy())
            .replace("{fino}", FINO)
            .replace("{sep}", std::path::MAIN_SEPARATOR_STR)
            .replace("{http}", &format!("http://{}", self.http))
            .replace("{http_port}", port)
    }

    /// A command that cannot see the user's Git configuration, home or locale.
    fn command(&self, program: &str, case: &Case) -> Result<Command, String> {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        let dirs = std::iter::once(self.stubs.clone()).chain(std::env::split_paths(&path));
        command
            .current_dir(&self.work)
            .env(
                "PATH",
                std::env::join_paths(dirs).map_err(|error| error.to_string())?,
            )
            .env("HOME", &self.home)
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // The temporary directory can be inside a repository.
            .env("GIT_CEILING_DIRECTORIES", self.work.parent().unwrap())
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z")
            .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z");
        for (name, value) in &case.env {
            command.env(name, self.expand(value));
        }
        Ok(command)
    }
}

fn relative(work: &Path, name: &str) -> Result<PathBuf, String> {
    let path = Path::new(name);
    let normal = path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    if normal && !name.is_empty() {
        Ok(work.join(path))
    } else {
        Err(format!("{name:?} is not a relative path inside the case"))
    }
}

fn prepare(place: &Place, case: &Case) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    fs::write(
        place.home.join(".gitconfig"),
        "[user]\n\tname = Cook\n\temail = cook@example.com\n[init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n",
    )
    .map_err(text)?;
    for (name, content) in &case.files {
        let path = relative(&place.work, name)?;
        if name.ends_with('/') {
            fs::create_dir_all(path).map_err(text)?;
            continue;
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(text)?;
        fs::write(path, content.bytes(&|text| place.expand(text))?).map_err(text)?;
    }
    for (name, body) in &case.stubs {
        write_stub(&place.stubs.join(name), body)?;
    }
    for argv in &case.setup {
        run_step(place, case, "setup", argv)?;
    }
    for (name, stamp) in &case.modified {
        let format = &time::format_description::well_known::Rfc3339;
        let stamp = time::OffsetDateTime::parse(stamp, format)
            .map_err(|error| format!("modified {name}: {error}"))?;
        fs::OpenOptions::new()
            .write(true)
            .open(relative(&place.work, name)?)
            .and_then(|file| file.set_modified(stamp.into()))
            .map_err(|error| format!("modified {name}: {error}"))?;
    }
    Ok(())
}

/// Runs a command of the manifest, which has to succeed, and returns its output.
fn run_step(place: &Place, case: &Case, key: &str, argv: &[String]) -> Result<Vec<u8>, String> {
    let argv: Vec<String> = argv.iter().map(|value| place.expand(value)).collect();
    let fail = |message: String| Err(format!("{key} command {argv:?} {message}"));
    let Some((program, args)) = argv.split_first() else {
        return fail("is empty".into());
    };
    let mut command = place.command(program, case)?;
    command.args(args);
    let program = match Program::start(command, Vec::new()) {
        Ok(program) => program,
        Err(error) => return fail(format!("did not start: {error}")),
    };
    let finished = program.finish(Instant::now() + Duration::from_secs(case.timeout_s));
    if finished.timed_out {
        return fail(format!(
            "was still running after {} s, so it was stopped",
            case.timeout_s
        ));
    }
    if finished.status != Some(0) {
        return fail(format!(
            "failed: {}",
            String::from_utf8_lossy(&finished.stderr)
        ));
    }
    match finished.problems.first() {
        Some(problem) => fail(format!("finished, but {problem}")),
        None => Ok(finished.stdout),
    }
}

#[cfg(unix)]
fn write_stub(path: &Path, body: &str) -> Result<(), String> {
    // Writing through a child keeps this process from holding the file open while
    // another worker forks, which would make running the stub fail with ETXTBSY.
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let written = child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("#!/bin/sh\n{body}\n").as_bytes());
    let status = child.wait().map_err(|error| error.to_string())?;
    written.map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cannot write the stub {}", path.display()))
    }
}

#[cfg(not(unix))]
fn write_stub(_path: &Path, _body: &str) -> Result<(), String> {
    Err("stubs are shell scripts, so limit the case to linux and macos".into())
}

fn run_case(root: &Path, script: &Script, case: &Case) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let area = tempfile::tempdir().map_err(text)?;
    // macOS reaches its temporary directory through a symlink. Scripts see the real path.
    let base = if cfg!(windows) {
        area.path().to_owned()
    } else {
        area.path().canonicalize().map_err(text)?
    };
    let mut server = Server::start().map_err(text)?;
    let place = Place {
        root: root.to_owned(),
        script: script.path.clone(),
        work: base.join("work"),
        home: base.join("home"),
        stubs: base.join("stubs"),
        http: server.address(),
        closed: OnceCell::new(),
        stalled: OnceCell::new(),
    };
    for dir in [&place.work, &place.home, &place.stubs] {
        fs::create_dir(dir).map_err(text)?;
    }
    let expand = |text: &str| place.expand(text);
    server.serve(&case.http, &expand)?;
    prepare(&place, case)?;
    let before = snapshot(&place.work)?;

    let mut command = place.command(FINO, case)?;
    match &script.manifest.command {
        Some(args) => command.args(args.iter().map(|value| place.expand(value))),
        None => command.arg(&script.path),
    };
    command.args(case.args.iter().map(|value| place.expand(value)));
    let finished = execute(command, case, &expand)?;

    let mut problems = finished.problems;
    let stopped = case.stop && !finished.timed_out;
    if finished.timed_out {
        problems.push(format!(
            "still running after {} s, so it was stopped",
            case.timeout_s
        ));
    } else if !stopped && finished.status != Some(case.status) {
        problems.push(format!(
            "exit status: expected {}, got {}",
            case.status,
            finished
                .status
                .map_or("a signal".to_owned(), |status| status.to_string())
        ));
    }
    compare_stdout(case, &finished.stdout, &expand, &mut problems)?;
    let stderr = String::from_utf8_lossy(&finished.stderr).replace("\r\n", "\n");
    match (&case.stderr, &case.stderr_contains) {
        (Some(exact), _) if stderr != place.expand(exact) => problems.push(format!(
            "stderr is not {:?}\nstderr was:\n{}",
            place.expand(exact),
            indent(&stderr)
        )),
        (_, Some(fragment)) if !stderr.contains(&place.expand(fragment)) => problems.push(format!(
            "stderr does not contain {:?}\nstderr was:\n{}",
            place.expand(fragment),
            indent(&stderr)
        )),
        (None, None) if !stderr.is_empty() => {
            problems.push(format!("unexpected stderr:\n{}", indent(&stderr)));
        }
        _ => {}
    }
    let after = snapshot(&place.work)?;
    compare_files(case, &before, &after, &expand, &mut problems)?;
    if let Some(verify) = &case.verify {
        match run_step(&place, case, "verify", &verify.run) {
            Ok(actual) => {
                let expected = verify.stdout.bytes(&expand)?;
                if expected != actual {
                    problems.push(format!(
                        "verify output differs (- expected, + actual)\n{}",
                        diff_bytes(&expected, &actual)
                    ));
                }
            }
            Err(problem) => problems.push(problem),
        }
    }
    problems.extend(server.finish());
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

struct Finished {
    status: Option<i32>,
    timed_out: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    problems: Vec<String>,
}

/// A running child whose output is read in the background.
struct Program {
    child: Child,
    stdout: Arc<Mutex<Vec<u8>>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// Disconnects when both output streams have ended.
    open: mpsc::Receiver<()>,
}

impl Program {
    fn start(mut command: Command, input: Vec<u8>) -> Result<Self, String> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        // These threads are not joined. A process that outlives the child can keep a
        // pipe open, and waiting for it would stop the whole suite.
        let mut stdin = child.stdin.take().unwrap();
        thread::spawn(move || {
            // A script that rejects its arguments can exit before reading stdin.
            let _ = stdin.write_all(&input);
        });
        let (sender, open) = mpsc::channel();
        let stdout = collect(child.stdout.take().unwrap(), sender.clone());
        let stderr = collect(child.stderr.take().unwrap(), sender);
        Ok(Self {
            child,
            stdout,
            stderr,
            open,
        })
    }

    /// Waits for the child, or kills it and everything it started at the deadline.
    fn finish(mut self, deadline: Instant) -> Finished {
        let mut problems = Vec::new();
        let mut timed_out = false;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    timed_out = true;
                    kill_tree(&mut self.child);
                    break self.child.wait().ok().and_then(|status| status.code());
                }
                Err(error) => {
                    problems.push(error.to_string());
                    break None;
                }
            }
        };
        if self.open.recv_timeout(OUTPUT_GRACE) == Err(mpsc::RecvTimeoutError::Timeout) {
            problems.push("a process it started still holds the output open".into());
            kill_tree(&mut self.child);
        }
        let take = |bytes: &Mutex<Vec<u8>>| std::mem::take(&mut *bytes.lock().unwrap());
        Finished {
            status,
            timed_out,
            stdout: take(&self.stdout),
            stderr: take(&self.stderr),
            problems,
        }
    }
}

fn collect(mut stream: impl Read + Send + 'static, open: mpsc::Sender<()>) -> Arc<Mutex<Vec<u8>>> {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&bytes);
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        while let Ok(count) = stream.read(&mut buffer) {
            if count == 0 {
                break;
            }
            output.lock().unwrap().extend_from_slice(&buffer[..count]);
        }
        drop(open);
    });
    bytes
}

/// Kills the process group of `child` and the groups of its descendants. Fino gives
/// each program it starts a group of its own, so the first group is not enough.
#[cfg(unix)]
fn kill_tree(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process_group};

    let root = i32::try_from(child.id()).unwrap();
    let mut groups = BTreeSet::from([root]);
    // A stopped script cannot start another program between the listing and the kill.
    let _ = kill_process_group(Pid::from_raw(root).unwrap(), Signal::STOP);
    let listing = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "pgid="])
        .output();
    if let Ok(listing) = listing {
        let text = String::from_utf8_lossy(&listing.stdout).into_owned();
        let rows: Vec<Vec<i32>> = text
            .lines()
            .map(|line| line.split_whitespace().flat_map(str::parse).collect())
            .collect();
        let mut tree = BTreeSet::from([root]);
        let mut size = 0;
        while tree.len() > size {
            size = tree.len();
            for row in &rows {
                if let [pid, parent, group] = row[..]
                    && tree.contains(&parent)
                {
                    tree.insert(pid);
                    groups.insert(group);
                }
            }
        }
    }
    for group in groups.into_iter().filter_map(Pid::from_raw) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

#[cfg(not(unix))]
fn kill_tree(child: &mut Child) {
    let _ = child.kill();
}

fn execute(
    command: Command,
    case: &Case,
    expand: &dyn Fn(&str) -> String,
) -> Result<Finished, String> {
    let mut program = Program::start(command, case.stdin.bytes(expand)?)?;
    let deadline = Instant::now() + Duration::from_secs(case.timeout_s);
    let mut problems = Vec::new();
    if !case.client.is_empty() {
        match wait_for_url(&mut program, deadline) {
            Some(address) => problems = http::send_all(&address, &case.client, expand),
            None => problems.push("the script printed no http://127.0.0.1 URL".into()),
        }
        if case.stop {
            kill_tree(&mut program.child);
        }
    }
    let mut finished = program.finish(deadline);
    problems.append(&mut finished.problems);
    Ok(Finished {
        problems,
        ..finished
    })
}

fn wait_for_url(program: &mut Program, deadline: Instant) -> Option<String> {
    while Instant::now() < deadline {
        let text = String::from_utf8_lossy(&program.stdout.lock().unwrap()).into_owned();
        if let Some((_, rest)) = text.split_once("http://127.0.0.1:") {
            let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
            // The character after the port shows that the number is complete.
            if rest.len() > port.len() {
                return Some(format!("127.0.0.1:{port}"));
            }
        }
        if matches!(program.child.try_wait(), Ok(Some(_))) {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
    None
}

fn compare_stdout(
    case: &Case,
    actual: &[u8],
    expand: &dyn Fn(&str) -> String,
    problems: &mut Vec<String>,
) -> Result<(), String> {
    let text = String::from_utf8_lossy(actual);
    if let Some(expected) = &case.stdout_json {
        let expected: serde_json::Value = serde_json::from_str(&expand(expected))
            .map_err(|error| format!("stdout_json is not JSON: {error}"))?;
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) if value == expected => {}
            Ok(value) => problems.push(format!(
                "stdout JSON differs (- expected, + actual)\n{}",
                diff(
                    &serde_json::to_string_pretty(&expected).unwrap(),
                    &serde_json::to_string_pretty(&value).unwrap()
                )
            )),
            Err(error) => problems.push(format!(
                "stdout is not one JSON value: {error}\nstdout was:\n{}",
                indent(&text)
            )),
        }
    } else if let Some(pattern) = &case.stdout_matches {
        let pattern = expand(pattern);
        let regex = regex::Regex::new(&format!("^(?:{})$", pattern.trim_end_matches('\n')))
            .map_err(|error| format!("stdout_matches: {error}"))?;
        if !regex.is_match(text.trim_end_matches('\n')) {
            problems.push(format!(
                "stdout does not match\n{}\nstdout was:\n{}",
                indent(&pattern),
                indent(&text)
            ));
        }
    } else {
        let expected = match &case.stdout {
            Some(content) => content.bytes(expand)?,
            None => Vec::new(),
        };
        if expected != actual {
            problems.push(format!(
                "stdout differs (- expected, + actual)\n{}",
                diff_bytes(&expected, actual)
            ));
        }
    }
    Ok(())
}

fn compare_files(
    case: &Case,
    before: &BTreeMap<String, Entry>,
    actual: &BTreeMap<String, Entry>,
    expand: &dyn Fn(&str) -> String,
    problems: &mut Vec<String>,
) -> Result<(), String> {
    let mut expected = before.clone();
    let mut place = |name: &str, entry: Entry| {
        let mut parent = name;
        while let Some((dir, _)) = parent.rsplit_once('/') {
            expected.insert(dir.to_owned(), Entry::Directory);
            parent = dir;
        }
        expected.insert(name.to_owned(), entry);
    };
    for (name, content) in &case.after {
        match name.strip_suffix('/') {
            Some(dir) => place(dir, Entry::Directory),
            None => place(name, Entry::File(content.bytes(expand)?)),
        }
    }
    for (name, target) in &case.after_links {
        place(name, Entry::Link(expand(target)));
    }
    for name in &case.gone {
        let name = name.trim_end_matches('/');
        let below = format!("{name}/");
        if !expected.contains_key(name) {
            return Err(format!("gone lists {name:?}, which was never there"));
        }
        expected.retain(|path, _| path != name && !path.starts_with(&below));
    }
    for name in &case.changed {
        match actual.get(name) {
            None => problems.push(format!("{name}: the script should have written it")),
            Some(found) if before.get(name) == Some(found) => problems.push(format!(
                "{name}: listed in changed, but the script did not change it"
            )),
            Some(_) => {}
        }
    }
    let names: BTreeSet<&String> = expected.keys().chain(actual.keys()).collect();
    for name in names {
        if case.changed.contains(name) {
            continue;
        }
        match (expected.get(name), actual.get(name)) {
            (wanted, found) if wanted == found => {}
            (None, _) => problems.push(format!(
                "{name}: the script created it, but the case does not list it in after or changed"
            )),
            (Some(_), None) => problems.push(format!("{name}: missing after the run")),
            (Some(Entry::File(wanted)), Some(Entry::File(found))) => problems.push(format!(
                "{name} differs (- expected, + actual)\n{}",
                diff_bytes(wanted, found)
            )),
            (Some(Entry::Link(wanted)), Some(Entry::Link(found))) => {
                problems.push(format!("{name}: links to {found:?}, expected {wanted:?}"));
            }
            _ => problems.push(format!("{name}: is the wrong kind of file")),
        }
    }
    Ok(())
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|line| format!("    {line}\n"))
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn diff_bytes(expected: &[u8], actual: &[u8]) -> String {
    match (std::str::from_utf8(expected), std::str::from_utf8(actual)) {
        (Ok(expected), Ok(actual)) => diff(expected, actual),
        _ => format!(
            "    binary content: expected {} bytes, got {} bytes",
            expected.len(),
            actual.len()
        ),
    }
}

/// Shows the lines between the common start and end of two texts.
pub fn diff(expected: &str, actual: &str) -> String {
    const CONTEXT: usize = 2;
    const LIMIT: usize = 40;
    let old: Vec<&str> = expected.split_inclusive('\n').collect();
    let new: Vec<&str> = actual.split_inclusive('\n').collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    // Escapes make trailing spaces, tabs and a missing final newline visible.
    let show = |line: &str| {
        let body = line.strip_suffix('\n');
        let text: String = body
            .unwrap_or(line)
            .chars()
            .map(|character| match character {
                '\t' => "\\t".to_owned(),
                '\r' => "\\r".to_owned(),
                other if other.is_control() => other.escape_default().to_string(),
                other => other.to_string(),
            })
            .collect();
        let text = match text.trim_end_matches(' ') {
            trimmed if trimmed.len() < text.len() => {
                format!("{trimmed}{}", "·".repeat(text.len() - trimmed.len()))
            }
            _ => text,
        };
        if body.is_some() {
            text
        } else {
            format!("{text} (no newline at end)")
        }
    };
    let mut out = format!("    line {}:\n", start + 1);
    let mut push = |mark: char, lines: &[&str]| {
        for line in lines.iter().take(LIMIT) {
            writeln!(out, "    {mark} {}", show(line)).unwrap();
        }
        if lines.len() > LIMIT {
            writeln!(out, "    {mark} ({} more lines)", lines.len() - LIMIT).unwrap();
        }
    };
    push(' ', &old[start.saturating_sub(CONTEXT)..start]);
    push('-', &old[start..old.len() - end]);
    push('+', &new[start..new.len() - end]);
    push(
        ' ',
        &old[old.len() - end..(old.len() - end + CONTEXT).min(old.len())],
    );
    out.trim_end_matches('\n').to_owned()
}
