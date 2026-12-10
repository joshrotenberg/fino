//! One connection-owned Luau workspace over a local stdio pipe.

use std::{
    fs::File,
    io::{self, BufRead, BufWriter, Read, Write},
    str,
    sync::{Arc, Mutex, mpsc},
    thread,
};

use fino::{
    InlineLanguage, InterruptHandle, Interrupted, Repl, ReplInput, load_inline,
    mlua::{self, Lua, Table, Value},
};
use serde::{Deserialize, Serialize};

const MAX_LINE: usize = 1 << 20;
const MAX_ID: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Describe { id: u64 },
    Eval { id: u64, code: String },
    Interrupt { id: u64, target: u64 },
}

impl Request {
    fn id(&self) -> u64 {
        match self {
            Self::Describe { id } | Self::Eval { id, .. } | Self::Interrupt { id, .. } => *id,
        }
    }
}

struct Evaluation {
    id: u64,
    code: String,
}

#[derive(Serialize)]
struct Message<'a> {
    id: Option<u64>,
    #[serde(flatten)]
    event: Event<'a>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event<'a> {
    Description {
        protocol: u8,
        language: &'static str,
        ops: [&'static str; 3],
    },
    Out {
        stream: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bytes: Option<&'a [u8]>,
    },
    Value {
        value: &'a str,
    },
    Done {
        status: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<&'a str>,
    },
}

enum Phase {
    Queued,
    Cancelled,
    Running,
}

struct Active {
    id: u64,
    phase: Phase,
}

struct Session {
    output: Mutex<BufWriter<File>>,
    active: Mutex<Option<Active>>,
    interrupt: InterruptHandle,
}

impl Session {
    fn send(&self, id: Option<u64>, event: Event<'_>) -> io::Result<()> {
        let mut output = self.output.lock().unwrap();
        serde_json::to_writer(&mut *output, &Message { id, event }).map_err(io::Error::other)?;
        output.write_all(b"\n")?;
        output.flush()
    }

    fn done(&self, id: Option<u64>, status: &'static str, error: Option<&str>) -> io::Result<()> {
        self.send(id, Event::Done { status, error })
    }

    fn output(&self, stream: &'static str, bytes: &[u8]) -> io::Result<()> {
        let id = self.active.lock().unwrap().as_ref().map(|active| active.id);
        let id = id.ok_or_else(|| io::Error::other("REPL output outside evaluation"))?;
        let text = str::from_utf8(bytes).ok();
        self.send(
            Some(id),
            Event::Out {
                stream,
                text,
                bytes: text.is_none().then_some(bytes),
            },
        )
    }

    fn cancel(&self, target: Option<u64>) -> bool {
        let mut current = self.active.lock().unwrap();
        let Some(active) = current.as_mut() else {
            return false;
        };
        if target.is_some_and(|id| id != active.id) {
            return false;
        }
        match active.phase {
            Phase::Queued => {
                active.phase = Phase::Cancelled;
                true
            }
            Phase::Cancelled => true,
            Phase::Running => self.interrupt.request(),
        }
    }

    fn start(&self) -> mlua::Result<()> {
        let mut current = self.active.lock().unwrap();
        let active = current.as_mut().expect("accepted evaluation");
        if matches!(active.phase, Phase::Cancelled) {
            return Err(mlua::Error::external(Interrupted));
        }
        active.phase = Phase::Running;
        Ok(())
    }
}

fn read_requests(
    mut input: impl BufRead,
    session: &Session,
    queue: &mpsc::SyncSender<Evaluation>,
) -> io::Result<()> {
    let mut last_id = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        if line.len() > MAX_LINE {
            session.done(None, "invalid", Some("request exceeds 1 MiB"))?;
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            session.done(
                None,
                "invalid",
                Some("request is missing its newline delimiter"),
            )?;
            return Ok(());
        }
        let request = serde_json::from_slice::<Request>(&line);
        let id = match &request {
            Ok(request) => Some(request.id()),
            Err(_) => serde_json::from_slice::<serde_json::Value>(&line)
                .ok()
                .and_then(|object| object.get("id")?.as_u64()),
        };
        let Some(id) = id.filter(|id| (*id > last_id) && (*id <= MAX_ID)) else {
            session.done(
                None,
                "invalid",
                Some("expected JSON with an increasing request ID in the safe integer range"),
            )?;
            continue;
        };
        last_id = id;
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                session.done(Some(id), "invalid", Some(&error.to_string()))?;
                continue;
            }
        };
        match request {
            Request::Describe { .. } => {
                session.send(
                    Some(id),
                    Event::Description {
                        protocol: 1,
                        language: "luau",
                        ops: ["describe", "eval", "interrupt"],
                    },
                )?;
                session.done(Some(id), "ok", None)?;
            }
            Request::Eval { code, .. } => {
                let accepted = {
                    let mut current = session.active.lock().unwrap();
                    if current.is_none() {
                        *current = Some(Active {
                            id,
                            phase: Phase::Queued,
                        });
                        true
                    } else {
                        false
                    }
                };
                if accepted {
                    queue
                        .send(Evaluation { id, code })
                        .map_err(io::Error::other)?;
                } else {
                    session.done(Some(id), "busy", None)?;
                }
            }
            Request::Interrupt { target, .. } => {
                let status = if session.cancel(Some(target)) {
                    "requested"
                } else {
                    "not_running"
                };
                session.done(Some(id), status, None)?;
            }
        }
    }
}

fn evaluate(repl: &mut Repl, session: &Session, eval: Evaluation) -> io::Result<()> {
    let result = session.interrupt.run(|| {
        session.start()?;
        match repl.eval(&eval.code)? {
            ReplInput::Incomplete => Err(mlua::Error::runtime("incomplete REPL input")),
            ReplInput::Display(text) => Ok(vec![text]),
            ReplInput::Values(values) => values.iter().map(super::cli_repl::render).collect(),
        }
    });
    *session.active.lock().unwrap() = None;
    let id = Some(eval.id);
    match result {
        Ok(values) => {
            for value in &values {
                session.send(id, Event::Value { value })?;
            }
            session.done(id, "ok", None)
        }
        Err(error) if error.downcast_ref::<Interrupted>().is_some() => {
            session.done(id, "interrupted", None)
        }
        Err(error) => session.done(id, "error", Some(&error.to_string())),
    }
}

struct PrintLine {
    session: Arc<Session>,
    bytes: Vec<u8>,
}

impl Write for PrintLine {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.session.output("stdout", &self.bytes)?;
        self.bytes.clear();
        Ok(())
    }
}

fn install_output(lua: &Lua, ctx: &Table, session: &Arc<Session>) -> mlua::Result<()> {
    let print = Arc::clone(session);
    super::cli_repl::install_print_to(lua, move || PrintLine {
        session: Arc::clone(&print),
        bytes: Vec::new(),
    })?;
    let io = lua.create_table()?;
    for (operation, stream, newline) in [
        ("write", "stdout", false),
        ("write-line", "stdout", true),
        ("write-error", "stderr", false),
        ("write-error-line", "stderr", true),
    ] {
        let session = Arc::clone(session);
        io.raw_set(
            operation,
            lua.create_function(move |_, value: Value| {
                let Value::String(value) = value else {
                    return Err(mlua::Error::runtime(format!(
                        "io.{operation} expects a string"
                    )));
                };
                if newline {
                    let mut bytes = value.as_bytes().to_vec();
                    bytes.push(b'\n');
                    session.output(stream, &bytes)?;
                } else {
                    session.output(stream, &value.as_bytes())?;
                }
                Ok(())
            })?,
        )?;
    }
    ctx.raw_set("io", io)
}

pub(super) fn run(mcp: bool) -> Result<(), Box<dyn std::error::Error>> {
    let output = super::cli_output::reserve_stdout()?;
    let interrupt = InterruptHandle::default();
    super::with_vm(false, &interrupt, |lua| {
        let session = Arc::new(Session {
            output: Mutex::new(BufWriter::new(output)),
            active: Mutex::new(None),
            interrupt: interrupt.clone(),
        });
        let ctx = super::cli_context(lua, &interrupt, None, mcp)?;
        install_output(lua, &ctx, &session)?;
        let environment = load_inline(lua, InlineLanguage::Luau, "")?
            .environment()
            .ok_or_else(|| io::Error::other("REPL environment unavailable"))?;
        let mut repl = Repl::in_environment(
            lua,
            environment,
            lua.create_table()?,
            Value::Table(lua.create_table()?),
            ctx,
            lua.create_table()?,
        )?;
        let (send, receive) = mpsc::sync_channel(1);
        let control = Arc::clone(&session);
        let reader = thread::Builder::new()
            .name("fino-repl-input".into())
            .spawn(move || {
                let result = read_requests(io::stdin().lock(), &control, &send);
                control.cancel(None);
                result
            })?;
        for eval in receive {
            evaluate(&mut repl, &session, eval)?;
        }
        reader
            .join()
            .map_err(|_| io::Error::other("REPL input thread panicked"))??;
        Ok(())
    })
}
