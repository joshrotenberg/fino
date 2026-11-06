//! Process-based presentation, separate from evaluation and terminal editing.
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

fn command_words(command: &str) -> io::Result<Vec<String>> {
    let words = shell_words::split(command)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if words.first().is_none_or(String::is_empty) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty command"));
    }
    Ok(words)
}

fn wait(child: &mut Child) -> io::Result<ExitStatus> {
    loop {
        match child.wait() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

/// A private temporary Fennel file. It intentionally survives Drop/process exit
/// for recovery; the caller explicitly discards it after successful submission.
/// Editors may atomically replace the file; read/write always use its current path.
pub struct EditorDraft {
    path: PathBuf,
}

impl EditorDraft {
    pub fn create(source: &str) -> io::Result<Self> {
        let mut file = tempfile::Builder::new()
            .prefix("fennel-repl-")
            .suffix(".fnl")
            .tempfile()?;
        file.write_all(source.as_bytes())?;
        file.flush()?;
        let (_, path) = file.keep().map_err(|error| error.error)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self) -> io::Result<String> {
        std::fs::read_to_string(&self.path)
    }

    pub fn save(&self, source: &str) -> io::Result<()> {
        std::fs::write(&self.path, source)
    }

    /// Remove the file after the caller has accepted its contents. A missing
    /// file is already discarded; other failures retain the recoverable path.
    pub fn discard(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// A blocking external editor process. Evaluation and review belong to the host.
pub struct ExternalEditor {
    words: Vec<String>,
}

impl ExternalEditor {
    pub fn from_command(command: &str) -> io::Result<Self> {
        command_words(command).map(|words| Self { words })
    }

    /// Use the first nonempty VISUAL / EDITOR value, falling back to `vi`.
    /// Quoting separates argv; there is no shell expansion or interpolation.
    pub fn from_env() -> io::Result<Self> {
        for name in ["VISUAL", "EDITOR"] {
            match std::env::var(name) {
                Ok(command) if !command.trim().is_empty() => return Self::from_command(&command),
                Ok(_) | Err(std::env::VarError::NotPresent) => {}
                Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidInput, error)),
            }
        }
        Self::from_command("vi")
    }

    /// Append the draft path as one argv item, inherit terminal I/O, wait/reap,
    /// and restore Unix terminal attributes even after cancellation or failure.
    pub fn edit(&self, draft: &EditorDraft) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        let mut terminal = TerminalState::capture()?;
        io::stdout().flush()?;
        let mut child = Command::new(&self.words[0])
            .args(&self.words[1..])
            .arg(draft.path())
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()?;
        let status = wait(&mut child);
        #[cfg(unix)]
        terminal.restore()?;
        status
    }
}

/// A pager executable and arguments, without shell expansion or evaluation.
/// The caller decides whether paging is appropriate (never for scripts/pipes).
pub struct Pager {
    words: Vec<String>,
}

impl Pager {
    /// Parse shell-style quoting only: substitutions, redirects and operators
    /// are literal arguments. Quote executable paths containing spaces.
    pub fn from_command(command: &str) -> io::Result<Self> {
        command_words(command).map(|words| Self { words })
    }

    /// PAGER overrides `less -FRX`. An empty/whitespace override disables paging.
    pub fn from_env() -> io::Result<Option<Self>> {
        let command = match std::env::var("PAGER") {
            Ok(command) => command,
            Err(std::env::VarError::NotPresent) => "less -FRX".into(),
            Err(error) => return Err(io::Error::new(io::ErrorKind::InvalidInput, error)),
        };
        if command.trim().is_empty() {
            Ok(None)
        } else {
            Self::from_command(&command).map(Some)
        }
    }

    /// Feed formatted text on stdin; inherit stdout/stderr and the controlling
    /// terminal. Always close the pipe and reap the child, including early quit.
    /// Unix terminal attributes are restored even if the child leaves raw mode.
    /// A nonzero/signal status is returned for the host to report as appropriate.
    pub fn show(&self, text: &str) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        let mut terminal = TerminalState::capture()?;
        io::stdout().flush()?;
        let mut child = Command::new(&self.words[0])
            .args(&self.words[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()?;
        let written = {
            let mut input = child.stdin.take().expect("piped pager stdin");
            input.write_all(text.as_bytes()).and_then(|()| {
                if text.ends_with('\n') {
                    Ok(())
                } else {
                    input.write_all(b"\n")
                }
            })
        };
        let status = wait(&mut child);
        #[cfg(unix)]
        terminal.restore()?;
        // Quitting before consuming the whole document is a normal pager action.
        match written {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
            _ => status,
        }
    }
}

#[cfg(unix)]
struct TerminalState(Option<rustix::termios::Termios>);

#[cfg(unix)]
impl TerminalState {
    fn capture() -> io::Result<Self> {
        use std::io::IsTerminal;
        let stdin = io::stdin();
        Ok(Self(if stdin.is_terminal() {
            Some(rustix::termios::tcgetattr(&stdin)?)
        } else {
            None
        }))
    }

    fn restore(&mut self) -> io::Result<()> {
        if let Some(state) = &self.0 {
            rustix::termios::tcsetattr(io::stdin(), rustix::termios::OptionalActions::Now, state)?;
            self.0 = None;
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for TerminalState {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}
