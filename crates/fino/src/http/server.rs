//! The loopback HTTP/1.1 listener.
//!
//! Connections live on the VM thread's event loop. A readable socket is
//! parsed in place and its request queued for `accept`; the Luau handler's
//! response is framed into the connection's output buffer and written with
//! one system call when the writer closes. Nothing here blocks or polls.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io::{self, Read, Write},
    net::Shutdown,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use hyper::StatusCode;
use mio::{
    Interest,
    net::{TcpListener, TcpStream},
};
use mlua::{AnyUserData, Error, Lua, LuaString, Table, Value};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{HttpError, REQUEST_LIMIT, bind_loopback, headers, listen_port, worker_permit};
use crate::{
    InterruptHandle,
    event_loop::{EventLoop, Handler, Readiness, Signal},
    task_resources::ResourceOwner,
};

mod direct;
mod request;

use request::{Body, Framing, Head, Progress};

/// The default number of connections one listener keeps open.
pub(crate) const DEFAULT_CONNECTIONS: usize = 16 * 1024;

// The largest request head, as in the earlier hyper-based listener.
const HEAD_LIMIT: usize = 8192 + 4096 * 100;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const LINGER_TIMEOUT: Duration = Duration::from_secs(2);
const ACCEPT_RETRY: Duration = Duration::from_secs(1);
// Expired connections are collected in batches at most this often.
const SWEEP_INTERVAL: Duration = Duration::from_millis(250);
// Request bytes one listener buffers across its connections.
const BUFFER_BUDGET: usize = 64 * 1024 * 1024;
// A response body up to this size is sent with its length when the writer
// closes before the task waits. A larger or slower body is chunked.
const STAGE_LIMIT: usize = 64 * 1024;
// Writers wait while a connection holds this much unsent output.
const HIGH_WATER: usize = 256 * 1024;
const LOW_WATER: usize = 64 * 1024;
const SCRATCH: usize = 16 * 1024;
const RETAINED_BUFFER: usize = 16 * 1024;
const LISTENER: usize = 0;
const SLOT_BITS: u32 = 24;
const SERIAL_LIMIT: u64 = 1 << 29;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// Waiting for a request or reading its head.
    Head,
    /// Reading the request body.
    Body,
    /// A complete request waits for `accept`.
    Queued,
    /// The handler holds the exchange and has not responded.
    Pending,
    /// The response head is buffered and its framing is still open.
    Staged,
    /// The response is being streamed in chunks or until close.
    Streaming,
    /// The remaining output is flushed, then the connection closes.
    Closing,
    /// Output is finished. The peer has a moment to close its side.
    Lingering,
}

struct Connection {
    socket: TcpStream,
    phase: Phase,
    /// The exchange Luau may answer, or zero.
    exchange: u64,
    /// The exchange Luau answered last.
    answered: u64,
    /// Bytes read from the socket. The current request starts at `start`.
    input: Vec<u8>,
    start: usize,
    /// How far the head search has looked, relative to `start`.
    scanned: usize,
    head: Head,
    body: Body,
    /// The socket may hold more input than was read.
    readable: bool,
    out: Vec<u8>,
    sent: usize,
    /// Response body bytes written before the framing is chosen.
    stage: Vec<u8>,
    keep_alive: bool,
    chunked: bool,
    /// The response has no body: a HEAD request or a 204 or 304 status.
    bodiless: bool,
    throttled: bool,
    deadline: Option<Instant>,
}

impl Connection {
    fn new(socket: TcpStream, now: Instant) -> Self {
        Self {
            socket,
            phase: Phase::Head,
            exchange: 0,
            answered: 0,
            input: Vec::new(),
            start: 0,
            scanned: 0,
            head: Head::default(),
            body: Body::default(),
            readable: false,
            out: Vec::new(),
            sent: 0,
            stage: Vec::new(),
            keep_alive: true,
            chunked: false,
            bodiless: false,
            throttled: false,
            deadline: Some(now + READ_TIMEOUT),
        }
    }

    fn unsent(&self) -> usize {
        self.out.len() - self.sent + self.stage.len()
    }
}

struct State {
    listener: Option<TcpListener>,
    connections: Vec<Option<Box<Connection>>>,
    free: Vec<usize>,
    live: usize,
    limit: usize,
    /// Slots whose complete request waits for `accept`.
    queue: VecDeque<usize>,
    /// Request bytes held in connection buffers.
    buffered: usize,
    /// Connections that stopped reading while the budget was spent.
    stalled: Vec<usize>,
    /// Connections with streamed output to send before the next poll.
    dirty: Vec<usize>,
    flush_requested: bool,
    /// The listener stopped accepting at the connection limit.
    full: bool,
    failure: Option<HttpError>,
    closed: bool,
    serial: u64,
    sweep: Option<Instant>,
    accept_retry: Option<Instant>,
    date: (u64, [u8; 29]),
    scratch: Box<[u8; SCRATCH]>,
    _permit: OwnedSemaphorePermit,
}

struct Server {
    event_loop: Rc<EventLoop>,
    index: Cell<usize>,
    state: RefCell<State>,
    /// A request was queued, or the listener closed or failed.
    accept: Signal,
    /// A connection's unsent output fell below the low-water mark.
    drained: Signal,
    /// Exchanges whose Luau handles were collected. See [`Guard`].
    abandoned: RefCell<Vec<u64>>,
}

/// Ends an exchange when Luau drops its handle without finishing it: an
/// unanswered request gets a 503 and an open response body ends.
struct Guard {
    server: Rc<Server>,
    id: u64,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let server = &self.server;
        // The collector can run inside a call that has the state borrowed.
        if let Ok(mut state) = server.state.try_borrow_mut()
            && state.exchange(self.id).is_none()
        {
            return;
        }
        server.abandoned.borrow_mut().push(self.id);
        server.event_loop.before_poll(server.index.get());
    }
}

fn would_block(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock
}

fn interrupted(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Interrupted
}

/// Format seconds since the Unix epoch as an IMF-fixdate.
fn http_date(seconds: u64) -> [u8; 29] {
    const DAYS: [&[u8; 3]; 7] = [b"Thu", b"Fri", b"Sat", b"Sun", b"Mon", b"Tue", b"Wed"];
    const MONTHS: [&[u8; 3]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    let days = seconds / 86_400;
    let second = seconds % 86_400;
    // Civil date from a day count, after Howard Hinnant's algorithm.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let mut text = *b"Thu, 01 Jan 1970 00:00:00 GMT";
    let two = |out: &mut [u8], value: u64| {
        out[0] = b'0' + (value / 10 % 10) as u8;
        out[1] = b'0' + (value % 10) as u8;
    };
    text[..3].copy_from_slice(DAYS[(days % 7) as usize]);
    two(&mut text[5..7], day);
    text[8..11].copy_from_slice(MONTHS[(month - 1) as usize]);
    two(&mut text[12..14], year / 100);
    two(&mut text[14..16], year);
    two(&mut text[17..19], second / 3600);
    two(&mut text[20..22], second / 60 % 60);
    two(&mut text[23..25], second % 60);
    text
}

fn push_decimal(out: &mut Vec<u8>, mut value: usize) {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[at..]);
}

fn push_chunk(out: &mut Vec<u8>, data: &[u8]) {
    if data.is_empty() {
        return;
    }
    let mut digits = [0u8; 16];
    let mut at = digits.len();
    let mut value = data.len();
    while value != 0 {
        at -= 1;
        digits[at] = b"0123456789abcdef"[value & 15];
        value >>= 4;
    }
    out.extend_from_slice(&digits[at..]);
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
}

fn header_name_byte(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte | 0x20),
        b'a'..=b'z' | b'0'..=b'9' => Some(byte),
        b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_'
        | b'`' | b'|' | b'~' => Some(byte),
        _ => None,
    }
}

/// Append one `name: value` line. Returns false, with nothing appended, for a
/// field the provider rejects.
fn push_field(out: &mut Vec<u8>, name: &[u8], value: &[u8]) -> bool {
    let line = out.len();
    for &byte in name {
        let Some(byte) = header_name_byte(byte) else {
            out.truncate(line);
            return false;
        };
        out.push(byte);
    }
    if matches!(
        &out[line..],
        b"" | b"host"
            | b"connection"
            | b"content-length"
            | b"transfer-encoding"
            | b"upgrade"
            | b"trailer"
    ) || !value
        .iter()
        .all(|&byte| byte == b'\t' || (byte >= b' ' && byte != 0x7f))
    {
        out.truncate(line);
        return false;
    }
    out.extend_from_slice(b": ");
    out.extend_from_slice(value);
    out.extend_from_slice(b"\r\n");
    true
}

/// Validate a handler's fields and return their lines in the given order.
fn response_fields(fields: Value) -> mlua::Result<Vec<u8>> {
    headers(fields.clone())?;
    let mut lines = Vec::new();
    if let Value::Table(rows) = fields {
        for row in rows.sequence_values::<Table>() {
            let row = row?;
            let name: LuaString = row.raw_get("name")?;
            let value: LuaString = row.raw_get("value")?;
            push_field(&mut lines, &name.as_bytes(), &value.as_bytes());
        }
    }
    Ok(lines)
}

fn response_status(status: Value) -> mlua::Result<StatusCode> {
    match status {
        Value::Integer(value) if (200..=599).contains(&value) => {
            StatusCode::from_u16(value as u16).map_err(|error| HttpError::lua("invalid", error))
        }
        _ => Err(HttpError::lua(
            "invalid",
            "response status must be an integer between 200 and 599",
        )),
    }
}

fn push_status(out: &mut Vec<u8>, status: StatusCode) {
    out.extend_from_slice(b"HTTP/1.1 ");
    out.extend_from_slice(status.as_str().as_bytes());
    out.push(b' ');
    out.extend_from_slice(status.canonical_reason().unwrap_or("Status").as_bytes());
    out.extend_from_slice(b"\r\n");
}

/// A request handed to Luau: its exchange id, method, target, header rows
/// and body.
type Taken = (u64, LuaString, LuaString, Table, LuaString);

enum Written {
    Accepted(usize),
    Full,
    Closed,
}

impl State {
    /// The connection whose request is next in line for `accept`.
    fn front(&mut self) -> Option<usize> {
        while let Some(&slot) = self.queue.front() {
            // A connection can close, and its slot be reused, while queued.
            if matches!(&self.connections[slot], Some(connection) if connection.phase == Phase::Queued)
            {
                return Some(slot);
            }
            self.queue.pop_front();
        }
        None
    }

    /// The id the next exchange on `slot` will carry.
    fn next_id(&self, slot: usize) -> u64 {
        ((self.serial % (SERIAL_LIMIT - 1) + 1) << SLOT_BITS) | slot as u64
    }

    /// The connection that still serves exchange `id`.
    fn exchange(&mut self, id: u64) -> Option<(usize, &mut Connection)> {
        let slot = (id & ((1 << SLOT_BITS) - 1)) as usize;
        let connection = self.connections.get_mut(slot)?.as_mut()?;
        (connection.exchange == id >> SLOT_BITS).then_some((slot, &mut **connection))
    }

    fn date(&mut self) -> [u8; 29] {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        if self.date.0 != seconds {
            self.date = (seconds, http_date(seconds));
        }
        self.date.1
    }
}

impl Server {
    fn token(&self, sub: usize) -> mio::Token {
        EventLoop::token(self.index.get(), sub)
    }

    /// Wake the loop for the earliest connection deadline, in batches.
    fn watch(&self, state: &mut State, deadline: Instant) {
        if state.sweep.is_none_or(|sweep| deadline < sweep) {
            state.sweep = Some(deadline);
            self.arm_timer(state);
        }
    }

    fn arm_timer(&self, state: &State) {
        let next = match (state.sweep, state.accept_retry) {
            (Some(sweep), Some(retry)) => Some(sweep.min(retry)),
            (sweep, retry) => sweep.or(retry),
        };
        self.event_loop.set_timer(self.index.get(), next);
    }

    fn request_flush(&self, state: &mut State, slot: usize) {
        state.dirty.push(slot);
        if !state.flush_requested {
            state.flush_requested = true;
            self.event_loop.before_poll(self.index.get());
        }
    }

    fn accept_connections(&self, state: &mut State) {
        loop {
            if state.live >= state.limit {
                // The backlog keeps later peers until a connection closes.
                state.full = true;
                return;
            }
            let Some(listener) = &state.listener else {
                return;
            };
            let mut socket = match listener.accept() {
                Ok((socket, _)) => socket,
                Err(error) if would_block(&error) => return,
                Err(error)
                    if interrupted(&error) || error.kind() == io::ErrorKind::ConnectionAborted =>
                {
                    continue;
                }
                Err(error) => {
                    // Out of descriptors or memory. Peers wait in the backlog.
                    if matches!(error.raw_os_error(), Some(code) if exhausted(code)) {
                        state.accept_retry = Some(Instant::now() + ACCEPT_RETRY);
                        self.arm_timer(state);
                    } else {
                        state.failure = Some(HttpError::new("accept", error));
                        state.listener = None;
                        self.accept.notify_all();
                    }
                    return;
                }
            };
            let _ = socket.set_nodelay(true);
            let slot = state.free.pop().unwrap_or_else(|| {
                state.connections.push(None);
                state.connections.len() - 1
            });
            if self
                .event_loop
                .registry()
                .register(
                    &mut socket,
                    self.token(slot + 1),
                    Interest::READABLE | Interest::WRITABLE,
                )
                .is_err()
            {
                state.free.push(slot);
                continue;
            }
            let now = Instant::now();
            state.connections[slot] = Some(Box::new(Connection::new(socket, now)));
            state.live += 1;
            self.watch(state, now + READ_TIMEOUT);
        }
    }

    fn close_connection(&self, state: &mut State, slot: usize) {
        let Some(mut connection) = state.connections.get_mut(slot).and_then(Option::take) else {
            return;
        };
        let _ = self
            .event_loop
            .registry()
            .deregister(&mut connection.socket);
        state.buffered -= connection.input.len() + connection.body.len();
        state.free.push(slot);
        state.live -= 1;
        if connection.throttled {
            self.drained.notify_all();
        }
        drop(connection);
        self.resume(state);
    }

    /// Continue work that waited for a connection slot or buffer space.
    fn resume(&self, state: &mut State) {
        if state.full && state.live < state.limit {
            state.full = false;
            self.accept_connections(state);
        }
        if !state.stalled.is_empty() && state.buffered < BUFFER_BUDGET {
            for slot in std::mem::take(&mut state.stalled) {
                self.read(state, slot);
            }
        }
    }

    /// Answer a request the listener rejects, then close the connection.
    fn reject(&self, state: &mut State, slot: usize, status: StatusCode) {
        let date = state.date();
        let Some(connection) = state.connections[slot].as_mut() else {
            return;
        };
        push_status(&mut connection.out, status);
        connection.out.extend_from_slice(b"date: ");
        connection.out.extend_from_slice(&date);
        connection
            .out
            .extend_from_slice(b"\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        connection.phase = Phase::Closing;
        connection.exchange = 0;
        connection.deadline = None;
        self.send(state, slot);
    }

    fn read(&self, state: &mut State, slot: usize) {
        loop {
            let Some(connection) = state.connections[slot].as_mut() else {
                return;
            };
            match connection.phase {
                Phase::Head | Phase::Body => {
                    if state.buffered >= BUFFER_BUDGET {
                        connection.readable = true;
                        state.stalled.push(slot);
                        return;
                    }
                }
                Phase::Lingering => {}
                // The request in flight is answered before more input is read.
                _ => {
                    connection.readable = true;
                    return;
                }
            }
            let count = match connection.socket.read(&mut state.scratch[..]) {
                Ok(0) => return self.close_connection(state, slot),
                Ok(count) => count,
                Err(error) if would_block(&error) => {
                    connection.readable = false;
                    return;
                }
                Err(error) if interrupted(&error) => continue,
                Err(_) => return self.close_connection(state, slot),
            };
            connection.readable = count == SCRATCH;
            if connection.phase == Phase::Lingering {
                if count < SCRATCH {
                    return;
                }
                continue;
            }
            let idle =
                connection.phase == Phase::Head && connection.input.len() == connection.start;
            connection.input.extend_from_slice(&state.scratch[..count]);
            state.buffered += count;
            if idle {
                // The first bytes of a request start its read timeout.
                let deadline = Instant::now() + READ_TIMEOUT;
                connection.deadline = Some(deadline);
                self.watch(state, deadline);
            }
            self.advance(state, slot);
            let more = state.connections[slot]
                .as_ref()
                .is_some_and(|connection| connection.readable);
            if !more {
                return;
            }
        }
    }

    /// Parse as much of the buffered input as the connection's phase allows.
    fn advance(&self, state: &mut State, slot: usize) {
        loop {
            let Some(connection) = state.connections[slot].as_mut() else {
                return;
            };
            match connection.phase {
                Phase::Head => {
                    let buffer = &mut connection.input[connection.start..];
                    if buffer.is_empty() {
                        return;
                    }
                    let progress = connection.head.parse(buffer, &mut connection.scanned);
                    match progress {
                        Progress::Partial if buffer.len() > HEAD_LIMIT => {
                            return self.reject(
                                state,
                                slot,
                                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                            );
                        }
                        Progress::Partial => return,
                        Progress::Invalid(status) => return self.reject(state, slot, status),
                        Progress::Complete => {}
                    }
                    connection.keep_alive = connection.head.keep_alive;
                    let framing = connection.head.framing;
                    if matches!(framing, Framing::Length(length) if length > REQUEST_LIMIT) {
                        return self.reject(state, slot, StatusCode::PAYLOAD_TOO_LARGE);
                    }
                    connection.body.begin(framing, connection.head.length);
                    connection.phase = Phase::Body;
                    if connection.head.expects_continue && !framing.is_empty() {
                        connection
                            .out
                            .extend_from_slice(b"HTTP/1.1 100 Continue\r\n\r\n");
                        self.send(state, slot);
                    }
                }
                Phase::Body => {
                    let before = connection.input.len() + connection.body.len();
                    let progress = connection
                        .body
                        .decode(&mut connection.input, connection.start);
                    let after = connection.input.len() + connection.body.len();
                    state.buffered = state.buffered + after - before;
                    match progress {
                        Progress::Partial => return,
                        Progress::Invalid(status) => return self.reject(state, slot, status),
                        Progress::Complete => {}
                    }
                    let Some(connection) = state.connections[slot].as_mut() else {
                        return;
                    };
                    connection.phase = Phase::Queued;
                    connection.deadline = None;
                    state.queue.push_back(slot);
                    self.accept.notify();
                    return;
                }
                _ => return,
            }
        }
    }

    /// Write buffered output. Returns false when the connection closed.
    fn send(&self, state: &mut State, slot: usize) -> bool {
        let Some(connection) = state.connections[slot].as_mut() else {
            return false;
        };
        while connection.sent < connection.out.len() {
            match connection.socket.write(&connection.out[connection.sent..]) {
                Ok(0) => {
                    self.close_connection(state, slot);
                    return false;
                }
                Ok(count) => connection.sent += count,
                Err(error) if would_block(&error) => break,
                Err(error) if interrupted(&error) => {}
                Err(_) => {
                    self.close_connection(state, slot);
                    return false;
                }
            }
        }
        if connection.sent == connection.out.len() {
            connection.out.clear();
            connection.sent = 0;
            if connection.out.capacity() > RETAINED_BUFFER {
                connection.out = Vec::new();
            }
            if connection.phase == Phase::Closing {
                // Let the peer read the response before the socket goes away.
                let _ = connection.socket.shutdown(Shutdown::Write);
                connection.phase = Phase::Lingering;
                let deadline = Instant::now() + LINGER_TIMEOUT;
                connection.deadline = Some(deadline);
                self.watch(state, deadline);
                self.read(state, slot);
                return state.connections[slot].is_some();
            }
        }
        if connection.throttled && connection.unsent() <= LOW_WATER {
            connection.throttled = false;
            self.drained.notify_all();
        }
        true
    }

    /// Choose chunked framing for a response whose writer is still open.
    fn commit(&self, connection: &mut Connection) {
        if connection.bodiless {
            connection.out.extend_from_slice(if connection.keep_alive {
                b"\r\n".as_slice()
            } else {
                b"connection: close\r\n\r\n".as_slice()
            });
        } else if connection.head.version == 0 {
            // HTTP/1.0 has no chunks. The body ends when the connection closes.
            connection.keep_alive = false;
            connection
                .out
                .extend_from_slice(b"connection: close\r\n\r\n");
            connection.out.extend_from_slice(&connection.stage);
        } else {
            connection.chunked = true;
            connection.out.extend_from_slice(if connection.keep_alive {
                b"transfer-encoding: chunked\r\n\r\n".as_slice()
            } else {
                b"transfer-encoding: chunked\r\nconnection: close\r\n\r\n".as_slice()
            });
            push_chunk(&mut connection.out, &connection.stage);
        }
        connection.stage.clear();
        connection.phase = Phase::Streaming;
    }

    /// Why `accept` has no request to return, when that is an error.
    fn check(&self, state: &State) -> mlua::Result<()> {
        if state.closed {
            return Err(HttpError::lua("closed", "server is closed"));
        }
        match (&state.failure, &state.listener) {
            (Some(failure), _) => Err(Error::external(failure.clone())),
            (None, None) => Err(HttpError::lua("closed", "server stopped listening")),
            (None, Some(_)) => Ok(()),
        }
    }

    /// Give the request at the front of the queue to Luau as exchange `id`.
    /// Luau already holds copies of its strings.
    fn hand_over(&self, state: &mut State, slot: usize, id: u64) {
        state.queue.pop_front();
        state.serial = id >> SLOT_BITS;
        let Some(connection) = state.connections[slot].as_mut() else {
            return;
        };
        connection.exchange = state.serial;
        connection.phase = Phase::Pending;
        // Release the request's bytes. Pipelined input behind it stays.
        let held = connection.input.len() + connection.body.len();
        connection.start += connection.body.consumed();
        connection.body.clear();
        connection.scanned = 0;
        if connection.start == connection.input.len() {
            connection.input.clear();
            connection.start = 0;
            if connection.input.capacity() > RETAINED_BUFFER {
                connection.input = Vec::new();
            }
        } else if connection.start >= RETAINED_BUFFER {
            connection.input.drain(..connection.start);
            connection.start = 0;
        }
        state.buffered -= held - connection.input.len();
        self.resume(state);
    }

    /// The next queued request as `(id, method, target, headers, body)`.
    fn next(&self, lua: &Lua) -> mlua::Result<Option<Taken>> {
        let mut state = self.state.borrow_mut();
        // Clear before looking, so a request queued afterwards is not missed.
        self.accept.clear();
        let state = &mut *state;
        self.reap(state);
        let Some(slot) = state.front() else {
            return self.check(state).map(|()| None);
        };
        let id = state.next_id(slot);
        let Some(connection) = state.connections[slot].as_ref() else {
            return Ok(None);
        };
        let request = &connection.input[connection.start..];
        let head = &connection.head;
        let method = lua.create_string(head.method(request))?;
        let target = lua.create_string(head.target(request))?;
        let fields = lua.create_table_with_capacity(head.fields.len(), 0)?;
        for (index, (name, value)) in head.fields(request).enumerate() {
            let row = lua.create_table_with_capacity(0, 2)?;
            row.raw_set("name", lua.create_string(name)?)?;
            row.raw_set("value", lua.create_string(value)?)?;
            fields.raw_set(index + 1, row)?;
        }
        let body = lua.create_string(connection.body.bytes(request))?;
        self.hand_over(state, slot, id);
        Ok(Some((id, method, target, fields, body)))
    }

    /// Start the response to a pending exchange. `fields` appends its lines.
    fn start(
        &self,
        state: &mut State,
        id: u64,
        status: StatusCode,
        fields: impl FnOnce(&mut Vec<u8>) -> bool,
    ) -> bool {
        let date = state.date();
        let Some((slot, connection)) = state.exchange(id) else {
            return false;
        };
        if connection.phase != Phase::Pending {
            return false;
        }
        let start = connection.out.len();
        push_status(&mut connection.out, status);
        connection.out.extend_from_slice(b"date: ");
        connection.out.extend_from_slice(&date);
        connection.out.extend_from_slice(b"\r\n");
        if !fields(&mut connection.out) {
            connection.out.truncate(start);
            return false;
        }
        connection.phase = Phase::Staged;
        connection.chunked = false;
        connection.bodiless = connection.head.is_head
            || matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED);
        // A handler that waits before closing the writer still sends the head.
        self.request_flush(state, slot);
        true
    }

    fn respond(&self, id: u64, status: Value, fields: Value) -> mlua::Result<()> {
        let status = response_status(status)?;
        let lines = response_fields(fields)?;
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let slot = (id & ((1 << SLOT_BITS) - 1)) as usize;
        let serial = id >> SLOT_BITS;
        let started = matches!(
            state.connections.get(slot),
            Some(Some(connection))
                if (connection.exchange == serial && connection.phase != Phase::Pending)
                    || connection.answered == serial
        );
        if started {
            return Err(HttpError::lua("closed", "response was already started"));
        }
        let begun = self.start(state, id, status, |out| {
            out.extend_from_slice(&lines);
            true
        });
        if begun {
            Ok(())
        } else {
            Err(HttpError::lua(
                "closed",
                "HTTP peer disconnected before the response",
            ))
        }
    }

    fn write(&self, id: u64, data: &[u8]) -> Written {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let Some((slot, connection)) = state.exchange(id) else {
            return Written::Closed;
        };
        if !matches!(connection.phase, Phase::Staged | Phase::Streaming) {
            return Written::Closed;
        }
        if data.is_empty() || connection.bodiless {
            return Written::Accepted(data.len());
        }
        let unsent = connection.unsent();
        if unsent >= HIGH_WATER {
            connection.throttled = true;
            return Written::Full;
        }
        let data = &data[..data.len().min(HIGH_WATER - unsent)];
        if connection.phase == Phase::Staged {
            connection.stage.extend_from_slice(data);
            if connection.stage.len() <= STAGE_LIMIT {
                return Written::Accepted(data.len());
            }
            self.commit(connection);
        } else if connection.chunked {
            push_chunk(&mut connection.out, data);
        } else {
            connection.out.extend_from_slice(data);
        }
        if connection.out.len() - connection.sent >= STAGE_LIMIT {
            if !self.send(state, slot) {
                return Written::Closed;
            }
        } else {
            self.request_flush(state, slot);
        }
        Written::Accepted(data.len())
    }

    fn finish(&self, id: u64) {
        let mut state = self.state.borrow_mut();
        self.complete(&mut state, id);
    }

    /// End exchanges that Luau dropped.
    fn reap(&self, state: &mut State) {
        let abandoned = std::mem::take(&mut *self.abandoned.borrow_mut());
        for id in abandoned {
            match state.exchange(id) {
                Some((slot, connection)) if connection.phase == Phase::Pending => {
                    self.reject(state, slot, StatusCode::SERVICE_UNAVAILABLE);
                }
                Some(_) => self.complete(state, id),
                None => {}
            }
        }
    }

    fn complete(&self, state: &mut State, id: u64) {
        let Some((slot, connection)) = state.exchange(id) else {
            return;
        };
        match connection.phase {
            Phase::Staged => {
                if !connection.bodiless {
                    connection.out.extend_from_slice(b"content-length: ");
                    push_decimal(&mut connection.out, connection.stage.len());
                    connection.out.extend_from_slice(b"\r\n");
                }
                connection.out.extend_from_slice(
                    match (connection.keep_alive, connection.head.version) {
                        (false, _) => b"connection: close\r\n\r\n".as_slice(),
                        (true, 0) => b"connection: keep-alive\r\n\r\n".as_slice(),
                        (true, _) => b"\r\n".as_slice(),
                    },
                );
                if !connection.bodiless {
                    connection.out.extend_from_slice(&connection.stage);
                }
                connection.stage.clear();
            }
            Phase::Streaming => {
                if connection.chunked {
                    connection.out.extend_from_slice(b"0\r\n\r\n");
                }
            }
            _ => return,
        }
        connection.answered = connection.exchange;
        connection.exchange = 0;
        if connection.stage.capacity() > RETAINED_BUFFER {
            connection.stage = Vec::new();
        }
        if connection.keep_alive {
            connection.phase = Phase::Head;
            let deadline = Instant::now()
                + if connection.input.len() > connection.start {
                    READ_TIMEOUT
                } else {
                    IDLE_TIMEOUT
                };
            connection.deadline = Some(deadline);
            self.watch(state, deadline);
        } else {
            connection.phase = Phase::Closing;
        }
        if !self.send(state, slot) {
            return;
        }
        // A pipelined request may already be buffered, or still in the socket.
        self.advance(state, slot);
        let unread = state.connections[slot]
            .as_ref()
            .is_some_and(|connection| connection.readable && connection.phase == Phase::Head);
        if unread {
            self.read(state, slot);
        }
    }

    fn close(&self) {
        let mut state = self.state.borrow_mut();
        if state.closed {
            return;
        }
        state.closed = true;
        if let Some(mut listener) = state.listener.take() {
            let _ = self.event_loop.registry().deregister(&mut listener);
        }
        for connection in state.connections.drain(..).flatten() {
            let mut connection = connection;
            let _ = self
                .event_loop
                .registry()
                .deregister(&mut connection.socket);
        }
        state.queue.clear();
        state.live = 0;
        drop(state);
        self.event_loop.remove(self.index.get());
        self.accept.notify_all();
        self.drained.notify_all();
    }
}

#[cfg(unix)]
fn exhausted(code: i32) -> bool {
    use rustix::io::Errno;
    [Errno::MFILE, Errno::NFILE, Errno::NOBUFS, Errno::NOMEM]
        .iter()
        .any(|errno| errno.raw_os_error() == code)
}

#[cfg(not(unix))]
fn exhausted(_: i32) -> bool {
    false
}

impl Handler for Server {
    fn ready(&self, sub: usize, readiness: Readiness) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if state.closed {
            return;
        }
        if sub == LISTENER {
            return self.accept_connections(state);
        }
        let slot = sub - 1;
        let Some(Some(connection)) = state.connections.get(slot) else {
            return;
        };
        let answering = matches!(
            connection.phase,
            Phase::Queued | Phase::Pending | Phase::Staged | Phase::Streaming
        );
        if readiness.closed && answering {
            // The peer went away while its request was in flight.
            return self.close_connection(state, slot);
        }
        if readiness.writable && !self.send(state, slot) {
            return;
        }
        if readiness.readable || readiness.closed {
            self.read(state, slot);
        }
    }

    fn expired(&self, now: Instant) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if state.closed {
            return;
        }
        if state.accept_retry.is_some_and(|retry| retry <= now) {
            state.accept_retry = None;
            self.accept_connections(state);
        }
        if state.sweep.is_some_and(|sweep| sweep <= now) {
            state.sweep = None;
            let mut next: Option<Instant> = None;
            for slot in 0..state.connections.len() {
                let Some((Some(deadline), phase)) = state.connections[slot]
                    .as_ref()
                    .map(|connection| (connection.deadline, connection.phase))
                else {
                    continue;
                };
                if deadline > now {
                    next = Some(next.map_or(deadline, |next| next.min(deadline)));
                } else if phase == Phase::Body {
                    self.reject(state, slot, StatusCode::REQUEST_TIMEOUT);
                } else {
                    self.close_connection(state, slot);
                }
            }
            state.sweep = next.map(|next| next.max(now + SWEEP_INTERVAL));
        }
        self.arm_timer(state);
    }

    fn flush(&self) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if state.closed {
            return;
        }
        self.reap(state);
        state.flush_requested = false;
        for slot in std::mem::take(&mut state.dirty) {
            let Some(connection) = state.connections.get_mut(slot).and_then(Option::as_mut) else {
                continue;
            };
            if connection.phase == Phase::Staged {
                self.commit(connection);
            }
            if connection.sent < connection.out.len() {
                self.send(state, slot);
            }
        }
    }
}

fn written(result: Written) -> Option<usize> {
    match result {
        Written::Accepted(count) => Some(count),
        Written::Full => Some(0),
        Written::Closed => None,
    }
}

fn body_tail(data: &[u8], offset: usize) -> mlua::Result<&[u8]> {
    data.get(offset..)
        .ok_or_else(|| HttpError::lua("invalid", "body write offset is out of range"))
}

/// The exchange table of the polling provider protocol.
fn exchange_table(
    lua: &Lua,
    server: &Rc<Server>,
    (id, method, target, fields, body): Taken,
) -> mlua::Result<Table> {
    let result = lua.create_table()?;
    result.raw_set("method", method)?;
    result.raw_set("target", target)?;
    result.raw_set("headers", fields)?;
    result.raw_set("body", body)?;
    let responder = Rc::new(Guard {
        server: server.clone(),
        id,
    });
    result.raw_set(
        "respond",
        lua.create_function(move |lua, (status, fields): (Value, Value)| {
            responder.server.respond(id, status, fields)?;
            let writer = lua.create_table()?;
            let body = responder.clone();
            writer.raw_set(
                "try_write",
                lua.create_function(move |_, (data, offset): (LuaString, usize)| {
                    let data = data.as_bytes();
                    Ok(written(body.server.write(id, body_tail(&data, offset)?)))
                })?,
            )?;
            let end = responder.clone();
            writer.raw_set(
                "close",
                lua.create_function(move |_, ()| {
                    end.server.finish(id);
                    Ok(())
                })?,
            )?;
            writer.raw_set("drained", responder.server.drained.clone())?;
            writer.set_readonly(true);
            Ok(writer)
        })?,
    )?;
    result.set_readonly(true);
    Ok(result)
}

/// The exchange operations keyed by exchange id, so `@fino/http` serves a
/// request without a host closure or a checked mlua call for each step.
fn direct_table(lua: &Lua, server: &Rc<Server>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set(
        "take",
        direct::function(lua, server, direct::take, c"take")?,
    )?;
    table.raw_set(
        "begin",
        direct::function(lua, server, direct::begin, c"begin")?,
    )?;
    table.raw_set(
        "write",
        direct::function(lua, server, direct::write, c"write")?,
    )?;
    table.raw_set(
        "finish",
        direct::function(lua, server, direct::finish, c"finish")?,
    )?;
    // The checked form of `begin`. It reports what `begin` declined.
    let respond = server.clone();
    table.raw_set(
        "respond",
        lua.create_function(move |_, (id, status, fields): (u64, Value, Value)| {
            respond.respond(id, status, fields)
        })?,
    )?;
    table.set_readonly(true);
    Ok(table)
}

pub(super) fn listen(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    connections: usize,
    (owner, port): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let port = listen_port(port)?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    InterruptHandle::check_active()?;
    let listener = bind_loopback(port)?;
    let addr = listener
        .local_addr()
        .map_err(|error| HttpError::lua("listen", error))?;
    let event_loop = EventLoop::current().map_err(|error| HttpError::lua("runtime", error))?;
    let server = Rc::new(Server {
        event_loop: event_loop.clone(),
        index: Cell::new(0),
        state: RefCell::new(State {
            listener: None,
            connections: Vec::new(),
            free: Vec::new(),
            live: 0,
            limit: connections.clamp(1, EventLoop::MAX_SUB.min(1 << SLOT_BITS) - 1),
            queue: VecDeque::new(),
            buffered: 0,
            stalled: Vec::new(),
            dirty: Vec::new(),
            flush_requested: false,
            full: false,
            failure: None,
            closed: false,
            serial: 0,
            sweep: None,
            accept_retry: None,
            date: (u64::MAX, [0; 29]),
            scratch: Box::new([0; SCRATCH]),
            _permit: permit,
        }),
        accept: Signal::default(),
        drained: Signal::default(),
        abandoned: RefCell::default(),
    });
    server.index.set(event_loop.add(server.clone()));
    let cleanup = server.clone();
    owner.register(move || {
        cleanup.close();
        Ok(())
    })?;
    let mut listener = TcpListener::from_std(listener);
    event_loop
        .registry()
        .register(&mut listener, server.token(LISTENER), Interest::READABLE)
        .map_err(|error| HttpError::lua("listen", error))?;
    server.state.borrow_mut().listener = Some(listener);

    let result = lua.create_table()?;
    result.raw_set("url", format!("http://{addr}"))?;
    let poll = server.clone();
    result.raw_set(
        "poll_accept",
        lua.create_function(move |lua, ()| {
            poll.next(lua)?
                .map(|request| exchange_table(lua, &poll, request))
                .transpose()
        })?,
    )?;
    result.raw_set("ready", server.accept.clone())?;
    result.raw_set("drained", server.drained.clone())?;
    result.raw_set("direct", direct_table(lua, &server)?)?;
    result.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            server.close();
            Ok(())
        })?,
    )?;
    result.set_readonly(true);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_use_the_fixed_http_format() {
        assert_eq!(&http_date(0), b"Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(&http_date(784_111_777), b"Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(&http_date(1_709_210_096), b"Thu, 29 Feb 2024 12:34:56 GMT");
        assert_eq!(&http_date(4_102_444_799), b"Thu, 31 Dec 2099 23:59:59 GMT");
    }

    #[test]
    fn chunks_carry_a_hexadecimal_length() {
        let mut out = Vec::new();
        push_chunk(&mut out, b"");
        push_chunk(&mut out, &[b'x'; 26]);
        assert_eq!(out, b"1a\r\nxxxxxxxxxxxxxxxxxxxxxxxxxx\r\n");
        let mut out = Vec::new();
        push_decimal(&mut out, 0);
        push_decimal(&mut out, 1_048_576);
        assert_eq!(out, b"01048576");
    }
}
