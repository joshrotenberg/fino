//! One connection-owned Luau workspace over a local stdio pipe.

mod rpc;

use std::{
    fs::File,
    io::{self, BufRead, BufWriter, Read, Write},
    str,
    sync::{Arc, Mutex, mpsc},
    thread,
};

use fino::{
    InlineLanguage, InterruptHandle, Interrupted, Repl, ReplInput, load_inline,
    mlua::{self, Value},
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
    reply: Reply,
}

#[derive(Clone)]
enum Reply {
    Legacy,
    Rpc(serde_json::Value),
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
        #[serde(flatten)]
        fields: Output<'a>,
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

#[derive(Serialize)]
struct Output<'a> {
    stream: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<&'a [u8]>,
}

enum Phase {
    Queued,
    Cancelled,
    Running,
}

struct Active {
    id: u64,
    phase: Phase,
    reply: Reply,
}

struct Session {
    output: Mutex<BufWriter<File>>,
    active: Mutex<Option<Active>>,
    interrupt: InterruptHandle,
    jsonrpc: bool,
}

impl Session {
    fn write(&self, message: impl Serialize) -> io::Result<()> {
        let mut output = self.output.lock().unwrap();
        serde_json::to_writer(&mut *output, &message).map_err(io::Error::other)?;
        output.write_all(b"\n")?;
        output.flush()
    }

    fn send(&self, id: Option<u64>, event: Event<'_>) -> io::Result<()> {
        self.write(Message { id, event })
    }

    fn done(&self, id: Option<u64>, status: &'static str, error: Option<&str>) -> io::Result<()> {
        self.send(id, Event::Done { status, error })
    }

    fn output(&self, stream: &'static str, bytes: &[u8]) -> io::Result<()> {
        let id = self.active.lock().unwrap().as_ref().map(|active| active.id);
        let id = id.ok_or_else(|| io::Error::other("REPL output outside evaluation"))?;
        let text = str::from_utf8(bytes).ok();
        let fields = Output {
            stream,
            text,
            bytes: text.is_none().then_some(bytes),
        };
        if self.jsonrpc {
            rpc::output(self, id, fields)
        } else {
            self.send(Some(id), Event::Out { fields })
        }
    }

    fn submit(&self, queue: &mpsc::SyncSender<Evaluation>, eval: Evaluation) -> io::Result<()> {
        {
            let mut current = self.active.lock().unwrap();
            if current.is_some() {
                return match &eval.reply {
                    Reply::Legacy => self.done(Some(eval.id), "busy", None),
                    Reply::Rpc(id) => rpc::busy(self, id),
                };
            }
            *current = Some(Active {
                id: eval.id,
                phase: Phase::Queued,
                reply: eval.reply.clone(),
            });
        }
        if let Reply::Rpc(id) = &eval.reply {
            rpc::started(self, eval.id, id)?;
        }
        queue.send(eval).map_err(io::Error::other)
    }

    fn invalid_frame(&self, message: &str) -> io::Result<()> {
        if self.jsonrpc {
            rpc::invalid_frame(self, message)
        } else {
            self.done(None, "invalid", Some(message))
        }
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
    let mut last_legacy_id = 0;
    let mut last_eval_id = 0;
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
            session.invalid_frame("request exceeds 1 MiB")?;
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            session.invalid_frame("request is missing its newline delimiter")?;
            return Ok(());
        }
        if session.jsonrpc {
            rpc::handle(&line, session, queue, &mut last_eval_id)?;
        } else {
            read_legacy(&line, session, queue, &mut last_legacy_id)?;
        }
    }
}

fn read_legacy(
    line: &[u8],
    session: &Session,
    queue: &mpsc::SyncSender<Evaluation>,
    last_id: &mut u64,
) -> io::Result<()> {
    let request = serde_json::from_slice::<Request>(line);
    let id = match &request {
        Ok(request) => Some(request.id()),
        Err(_) => serde_json::from_slice::<serde_json::Value>(line)
            .ok()
            .and_then(|object| object.get("id")?.as_u64()),
    };
    let Some(id) = id.filter(|id| (*id > *last_id) && (*id <= MAX_ID)) else {
        return session.done(
            None,
            "invalid",
            Some("expected JSON with an increasing request ID in the safe integer range"),
        );
    };
    *last_id = id;
    match request {
        Ok(Request::Describe { .. }) => {
            session.send(
                Some(id),
                Event::Description {
                    protocol: 1,
                    language: "luau",
                    ops: ["describe", "eval", "interrupt"],
                },
            )?;
            session.done(Some(id), "ok", None)
        }
        Ok(Request::Eval { code, .. }) => session.submit(
            queue,
            Evaluation {
                id,
                code,
                reply: Reply::Legacy,
            },
        ),
        Ok(Request::Interrupt { target, .. }) => {
            session.done(Some(id), interrupt_status(session, target), None)
        }
        Err(error) => session.done(Some(id), "invalid", Some(&error.to_string())),
    }
}

fn interrupt_status(session: &Session, target: u64) -> &'static str {
    if session.cancel(Some(target)) {
        "requested"
    } else {
        "not_running"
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
    let mut current = session.active.lock().unwrap();
    let sent = match eval.reply {
        Reply::Legacy => finish_legacy(session, eval.id, result),
        Reply::Rpc(id) => rpc::finish(session, &id, result),
    };
    *current = None;
    sent
}

fn finish_legacy(session: &Session, id: u64, result: mlua::Result<Vec<String>>) -> io::Result<()> {
    let id = Some(id);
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

pub(super) fn run(mcp: bool, jsonrpc: bool) -> Result<(), Box<dyn std::error::Error>> {
    let output = super::cli_output::reserve_stdout()?;
    let interrupt = InterruptHandle::default();
    super::with_vm(false, &interrupt, |lua| {
        let session = Arc::new(Session {
            output: Mutex::new(BufWriter::new(output)),
            active: Mutex::new(None),
            interrupt: interrupt.clone(),
            jsonrpc,
        });
        let ctx = super::cli_context(lua, &interrupt, None, mcp)?;
        let events = Arc::clone(&session);
        super::cli_output::install_output(lua, &ctx, move |stream, bytes| {
            events.output(stream, bytes)
        })?;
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
