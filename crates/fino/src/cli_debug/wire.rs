use std::{
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use fino::InterruptHandle;
use rustix::{io::fcntl_dupfd_cloexec, stdio::dup2_stdin};
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_HEADER: usize = 8192;
const MAX_BODY: usize = 1 << 20;

#[derive(Deserialize)]
pub(super) struct Request {
    pub seq: u64,
    #[serde(rename = "type")]
    kind: String,
    pub command: String,
    #[serde(default)]
    pub arguments: Value,
}

fn read_request(input: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut remaining = MAX_HEADER;
    let mut length = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take((remaining + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if size == 0 && remaining == MAX_HEADER {
            return Ok(None);
        }
        if size > remaining || !line.ends_with(b"\r\n") {
            return Err(io::Error::other("invalid DAP header"));
        }
        remaining -= size;
        line.truncate(size - 2);
        if line.is_empty() {
            break;
        }
        let header = str::from_utf8(&line).map_err(io::Error::other)?;
        let (key, value) = header
            .split_once(':')
            .ok_or_else(|| io::Error::other("invalid DAP header field"))?;
        if key.eq_ignore_ascii_case("Content-Length")
            && length
                .replace(value.trim().parse::<usize>().map_err(io::Error::other)?)
                .is_some()
        {
            return Err(io::Error::other("duplicate DAP Content-Length"));
        }
    }

    let length = length
        .filter(|&length| length > 0 && length <= MAX_BODY)
        .ok_or_else(|| io::Error::other("invalid DAP Content-Length"))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    let request: Request = serde_json::from_slice(&body).map_err(io::Error::other)?;
    if request.kind != "request" {
        return Err(io::Error::other("expected a DAP request"));
    }
    Ok(Some(request))
}

pub(super) struct Inbox {
    pub requests: mpsc::Receiver<Request>,
    pub closed: Arc<AtomicBool>,
    pub running: Arc<AtomicBool>,
    pub reader: thread::JoinHandle<io::Result<()>>,
}

pub(super) fn input(interrupt: InterruptHandle, wire: Wire) -> io::Result<Inbox> {
    let mut input = BufReader::new(File::from(fcntl_dupfd_cloexec(io::stdin(), 3)?));
    // The debuggee and its children see EOF on stdin. Only this reader owns
    // the original command pipe.
    dup2_stdin(File::open("/dev/null")?)?;
    let (send, requests) = mpsc::sync_channel(16);
    let closed = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(false));
    let ended = closed.clone();
    let active = running.clone();
    let reader = thread::Builder::new()
        .name("fino-debug-input".into())
        .spawn(move || {
            let result = (|| {
                while let Some(request) = read_request(&mut input)? {
                    if request.command == "disconnect" {
                        ended.store(true, Ordering::Release);
                        interrupt.request();
                        // Interrupt first so the VM can drain a full queue.
                        let _ = send.send(request);
                        break;
                    }
                    if active.load(Ordering::Acquire) {
                        if request.command == "threads" {
                            wire.reply(&request, Ok(super::threads(true)))?;
                        } else {
                            wire.reply(
                                &request,
                                Err("request unavailable while the debuggee is running"),
                            )?;
                        }
                        continue;
                    }
                    match send.try_send(request) {
                        Ok(()) => {}
                        Err(mpsc::TrySendError::Full(request)) => {
                            wire.reply(&request, Err("DAP request queue is full"))?;
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                }
                Ok(())
            })();
            ended.store(true, Ordering::Release);
            interrupt.request();
            result
        })?;
    Ok(Inbox {
        requests,
        closed,
        running,
        reader,
    })
}

struct Stream {
    output: BufWriter<File>,
    sequence: u64,
}

#[derive(Clone)]
pub(super) struct Wire(Arc<Mutex<Stream>>);

impl Wire {
    pub fn new(file: File) -> Self {
        Self(Arc::new(Mutex::new(Stream {
            output: BufWriter::new(file),
            sequence: 0,
        })))
    }

    fn send(&self, mut message: Value) -> io::Result<()> {
        let mut stream = self.0.lock().unwrap();
        stream.sequence += 1;
        message["seq"] = json!(stream.sequence);
        let body = serde_json::to_vec(&message).map_err(io::Error::other)?;
        write!(stream.output, "Content-Length: {}\r\n\r\n", body.len())?;
        stream.output.write_all(&body)?;
        stream.output.flush()
    }

    pub fn reply(&self, request: &Request, result: Result<Value, &str>) -> io::Result<()> {
        let mut response = json!({
            "type": "response", "request_seq": request.seq, "command": request.command,
            "success": result.is_ok(),
        });
        match result {
            Ok(body) if !body.is_null() => response["body"] = body,
            Ok(_) => {}
            Err(message) => response["message"] = json!(message),
        }
        self.send(response)
    }

    pub fn event(&self, name: &str, body: Value) -> io::Result<()> {
        let mut event = json!({"type": "event", "event": name});
        if !body.is_null() {
            event["body"] = body;
        }
        self.send(event)
    }

    pub fn output(&self, stream: &'static str, bytes: &[u8]) -> io::Result<()> {
        self.event(
            "output",
            json!({"category": stream, "output": String::from_utf8_lossy(bytes)}),
        )
    }
}
