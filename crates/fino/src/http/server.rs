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
use mlua::{AnyUserData, Error, Lua, LuaString, Table, Value, WeakLua};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{HttpError, REQUEST_LIMIT, bind_loopback, headers, listen_port, worker_permit};
use crate::{
    HttpLimits, InterruptHandle,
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
/// How long a request head, and then its body, may take to arrive.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a connection may wait between requests.
pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a peer may take no response bytes before it is closed. A
/// client that limits its rate can read in bursts many seconds apart.
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
// What the system may hold of a connection's unsent output. A socket reports
// that it can take more once about a third of its buffer has drained, so a
// small buffer makes a slow reader's progress show at short intervals, and
// bounds what a peer that stops reading holds outside the process.
const SEND_BUFFER: usize = 128 * 1024;
// An exchange that Luau leaves untouched this long may have been dropped by
// its handler, which only the collector can tell. See `Server::collect`.
const COLLECT_FIRST: Duration = Duration::from_secs(1);
const COLLECT_LIMIT: Duration = Duration::from_secs(60);
// Each look at an exchange doubles the wait for the next, this many times.
const COLLECT_LOOKS: u8 = 6;
// An exchange that has been through a run of the collector waits at least
// this many times as long as the run took before the next.
const COLLECT_REST: u32 = 8;
// The collector is then run in slices this long, this far apart. Nothing
// waits on it for longer than a slice, or than the collector's largest single
// step, which is the marking of the largest table.
const COLLECT_SLICE: Duration = Duration::from_millis(1);
const COLLECT_PAUSE: Duration = Duration::from_millis(3);
// A value dropped while a cycle is under way can outlive that cycle, so the
// slices go on until the collector has finished this many.
const COLLECT_CYCLES: u8 = 2;
// How long `accept` hands out requests before the loop gets a turn. Clients
// that send their next requests ahead could otherwise keep the queue from
// ever running empty, and the script from ever parking. The unit tests hold
// a batch for as long as a slow machine takes to fill the output limit.
const TURN: Duration = Duration::from_millis(if cfg!(test) { 60_000 } else { 5 });
// How long `accept` may look for new requests itself, instead of parking the
// task, after the scheduler last had the loop. A client that waits for its
// answer before it sends again often has the next request on its way by the
// time the queue is empty, and parking costs more than looking.
const LOOK_AHEAD: Duration = Duration::from_millis(1);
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
/// The default for the unsent response bytes one listener holds.
pub(crate) const OUTPUT_BUFFER: usize = 256 * 1024 * 1024;
// A body write shorter than this joins the writes around it in one chunk.
const COALESCE: usize = 4096;
// More than the bytes that frame one write as a chunk, or that end a response.
const FRAMING: usize = 64;
const SCRATCH: usize = 16 * 1024;
const RETAINED_BUFFER: usize = 16 * 1024;
// A buffer of this capacity is handed back to the system when its connection
// closes. See `release`.
#[cfg(target_os = "linux")]
const RELEASE: usize = 64 * 1024;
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
    /// Response body bytes that are not framed yet: all of them until the
    /// framing is chosen, and afterwards short writes that share a chunk.
    stage: Vec<u8>,
    /// The connection is in the list of those to flush before the next poll.
    dirty: bool,
    /// The unsent bytes counted in the listener's total.
    counted: usize,
    keep_alive: bool,
    chunked: bool,
    /// The response has no body: a HEAD request or a 204 or 304 status.
    bodiless: bool,
    throttled: bool,
    /// The peer closed its sending side. Input is read through to its end.
    half_closed: bool,
    /// When the current phase gives up on the peer.
    deadline: Option<Instant>,
    /// The socket took everything offered since it last reported room.
    writable: bool,
    /// When unsent output that the peer is not taking gives up on it.
    stall: Option<Instant>,
    /// What the system still held for the peer when `stall` was set.
    held: Option<usize>,
    /// Luau took, answered or wrote to the current exchange since the
    /// listener last looked over its exchanges. See `Server::collect`.
    active: bool,
    /// How many runs of the collector the exchange has been open through
    /// untouched, and when it is due the next.
    looks: u8,
    look: Option<Instant>,
}

impl Connection {
    fn new(socket: TcpStream, deadline: Option<Instant>) -> Self {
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
            dirty: false,
            counted: 0,
            keep_alive: true,
            chunked: false,
            bodiless: false,
            throttled: false,
            half_closed: false,
            writable: true,
            deadline,
            stall: None,
            held: None,
            active: false,
            looks: 0,
            look: None,
        }
    }

    fn unsent(&self) -> usize {
        self.out.len() - self.sent + self.stage.len()
    }

    /// Output waits for the peer. Its next request waits too, so a peer
    /// that sends requests without reading responses holds one response.
    fn blocked(&self) -> bool {
        self.sent < self.out.len()
    }

    /// Before `more` bytes join the output, drop the bytes already sent if
    /// the buffer would otherwise grow, or once they outweigh the rest, which
    /// then costs less to move than they did to send. A response that the
    /// peer never quite catches up with stays within what a writer may leave
    /// unsent, and the memory it touches stays near what is unsent.
    fn reclaim(&mut self, more: usize) {
        let unsent = self.out.len() - self.sent;
        if self.sent > 0 && (self.out.len() + more > self.out.capacity() || self.sent >= unsent) {
            self.out.drain(..self.sent);
            self.sent = 0;
        }
    }

    /// Frame the body bytes that waited to share a chunk.
    fn frame(&mut self) {
        if self.chunked {
            push_chunk(&mut self.out, &self.stage);
        } else {
            self.out.extend_from_slice(&self.stage);
        }
        self.stage.clear();
    }
}

struct State {
    listener: Option<TcpListener>,
    connections: Vec<Option<Box<Connection>>>,
    free: Vec<usize>,
    live: usize,
    limits: HttpLimits,
    /// Slots whose complete request waits for `accept`.
    queue: VecDeque<usize>,
    /// Request bytes held in connection buffers.
    buffered: usize,
    /// Connections that stopped reading while the budget was spent.
    stalled: Vec<usize>,
    /// Connections with streamed output to send before the next poll. A
    /// connection is listed once, whatever number of writes it took.
    dirty: Vec<usize>,
    /// Those among them whose response is finished and waits only for the
    /// others that will leave with it.
    finished: Vec<usize>,
    flush_requested: bool,
    /// When `accept` handed out its first request since the loop's last
    /// turn, and whether it now leaves the rest of the queue for the next.
    turn: Option<Instant>,
    paused: bool,
    /// Requests handed out since the queue was last empty.
    batch: usize,
    /// The scheduler's turn in which `accept` began to look ahead, and when.
    ahead: (u64, Option<Instant>),
    /// Response bytes held unsent across all connections.
    output: usize,
    /// The listener stopped accepting at the connection limit.
    full: bool,
    failure: Option<HttpError>,
    closed: bool,
    serial: u64,
    sweep: Option<Instant>,
    accept_retry: Option<Instant>,
    /// When to look over the open exchanges next, and whether that is
    /// within the time a new exchange is left alone.
    collect: Option<Instant>,
    looking: bool,
    /// How long an untouched exchange is left alone before the collector
    /// runs for it: a request without its response, and a response without
    /// its end.
    patience: [Duration; 2],
    /// The collector's last run was for an exchange of that kind that had
    /// not been through a run before.
    probing: [bool; 2],
    /// The collector finished a run that `patience` has yet to learn from.
    passed: bool,
    /// An exchange that Luau dropped was ended since the run began.
    reaped: bool,
    /// When the collector's current run began, and how long the last took.
    began: Option<Instant>,
    ran: Duration,
    /// Cycles the collector has yet to finish for the listener, and when
    /// its next slice runs.
    cycles: u8,
    slice: Option<Instant>,
    date: (u64, [u8; 29]),
    scratch: Box<[u8; SCRATCH]>,
    /// The listener's place among the provider's workers, until it closes.
    permit: Option<OwnedSemaphorePermit>,
}

struct Server {
    event_loop: Rc<EventLoop>,
    lua: WeakLua,
    index: Cell<usize>,
    state: RefCell<State>,
    /// A request was queued, or the listener closed or failed.
    accept: Signal,
    /// A connection's unsent output fell below the low-water mark.
    drained: Signal,
    /// Exchanges whose Luau handles were collected. See [`Guard`].
    abandoned: RefCell<Vec<u64>>,
    /// A reused buffer for the field lines of a response head.
    lines: Cell<Lines>,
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

/// The lower-case form of each byte a field name may hold, and zero for
/// every other byte.
const NAME_BYTES: [u8; 256] = {
    let mut lower = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        lower[byte] = match byte as u8 {
            upper @ b'A'..=b'Z' => upper | 0x20,
            other @ (b'a'..=b'z'
            | b'0'..=b'9'
            | b'!'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~') => other,
            _ => 0,
        };
        byte += 1;
    }
    lower
};

/// The field lines of a response head, in the order the handler gave them.
#[derive(Default)]
struct Lines {
    text: Vec<u8>,
    /// One of the lines is a `date` field.
    dated: bool,
}

impl Lines {
    fn clear(&mut self) {
        self.text.clear();
        self.dated = false;
    }

    /// Append one `name: value` line. Returns false, with nothing appended,
    /// for a field the provider rejects.
    fn push(&mut self, name: &[u8], value: &[u8]) -> bool {
        let out = &mut self.text;
        let line = out.len();
        out.extend(name.iter().map(|&byte| NAME_BYTES[usize::from(byte)]));
        let lower = &out[line..];
        if lower.contains(&0)
            || matches!(
                lower,
                b"" | b"host"
                    | b"connection"
                    | b"content-length"
                    | b"transfer-encoding"
                    | b"upgrade"
                    | b"trailer"
            )
            || !value
                .iter()
                .all(|&byte| byte == b'\t' || (byte >= b' ' && byte != 0x7f))
        {
            out.truncate(line);
            return false;
        }
        self.dated |= lower == b"date";
        out.extend_from_slice(b": ");
        out.extend_from_slice(value);
        out.extend_from_slice(b"\r\n");
        true
    }
}

/// Validate a handler's fields and return their lines in the given order.
fn response_fields(fields: Value) -> mlua::Result<Lines> {
    headers(fields.clone())?;
    let mut lines = Lines::default();
    if let Value::Table(rows) = fields {
        for row in rows.sequence_values::<Table>() {
            let row = row?;
            let name: LuaString = row.raw_get("name")?;
            let value: LuaString = row.raw_get("value")?;
            lines.push(&name.as_bytes(), &value.as_bytes());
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

    /// Wake the loop for the earliest connection deadline, in batches. A
    /// limit too long for the clock gives no deadline, and nothing to watch.
    fn watch(&self, state: &mut State, deadline: Option<Instant>) {
        if let Some(deadline) = deadline
            && state.sweep.is_none_or(|sweep| deadline < sweep)
        {
            state.sweep = Some(deadline);
            self.arm_timer(state);
        }
    }

    /// Bring the listener's count of unsent bytes up to date with `slot`.
    fn account(&self, state: &mut State, slot: usize) {
        let Some(connection) = state.connections[slot].as_mut() else {
            return;
        };
        let unsent = connection.unsent();
        state.output = state.output + unsent - connection.counted;
        connection.counted = unsent;
        #[cfg(test)]
        MOST_HELD.with(|most| {
            // What the buffers hold, whether or not it has been counted.
            let held = state.connections.iter().flatten();
            most.set(most.get().max(held.map(|held| held.unsent()).sum()));
        });
    }

    /// Make room within the listener's limit for `more` unsent bytes. No
    /// writer waits for that room: a peer that reads slowly holds up its own
    /// response and nobody else's. Output that waits only for the flush
    /// before the next poll, or for the rest of a batch, is offered to its
    /// sockets first. What then remains is held for peers that are not
    /// taking it, and the ones that have gone longest without taking
    /// anything are closed.
    fn shed(&self, state: &mut State, more: usize) {
        let limit = state.limits.server_output_buffer;
        if state.output.saturating_add(more) <= limit {
            return;
        }
        for index in 0..state.dirty.len() {
            let slot = state.dirty[index];
            let Some(connection) = state.connections[slot].as_deref_mut() else {
                continue;
            };
            if !connection.dirty {
                continue;
            }
            match connection.phase {
                Phase::Staged => self.commit(connection),
                Phase::Streaming => connection.frame(),
                _ => {}
            }
            self.send(state, slot);
        }
        if state.output.saturating_add(more) <= limit {
            return;
        }
        let mut stalled: Vec<_> = state
            .connections
            .iter()
            .enumerate()
            .filter_map(|(slot, connection)| {
                let connection = connection.as_deref()?;
                // Only a socket that has refused output marks a slow peer.
                // One with no write timeout counts as the latest.
                (connection.blocked() && !connection.writable).then_some((
                    connection.stall.is_none(),
                    connection.stall,
                    slot,
                ))
            })
            .collect();
        stalled.sort_unstable();
        // Some room is left over, so that a listener at its limit does not
        // search its connections for every write.
        let goal = limit
            .saturating_sub(more)
            .saturating_sub(HIGH_WATER.min(limit / 8));
        for (_, _, slot) in stalled {
            if state.output <= goal {
                break;
            }
            self.close_connection(state, slot);
        }
    }

    fn arm_timer(&self, state: &State) {
        let next = [state.sweep, state.accept_retry, state.collect, state.slice]
            .into_iter()
            .flatten()
            .min();
        self.event_loop.set_timer(self.index.get(), next);
    }

    fn request_flush(&self, state: &mut State, slot: usize) {
        if let Some(connection) = state.connections[slot].as_mut()
            && !connection.dirty
        {
            connection.dirty = true;
            state.dirty.push(slot);
        }
        self.request_turn(state);
    }

    /// Whether `accept` has handed out requests for so long that the queue
    /// has to wait for the loop. The script then parks as it does when no
    /// request waits, which lets its timers and other tasks run, and the
    /// flush before the next poll wakes it again.
    fn turn_over(&self, state: &mut State) -> bool {
        let now = Instant::now();
        let since = *state.turn.get_or_insert(now);
        state.paused = now - since >= TURN;
        // The flush also starts the next turn's time.
        self.request_turn(state);
        state.paused
    }

    /// Whether `accept`, whose queue is empty, has the loop look for requests
    /// before the task parks. It does after several requests: they come from
    /// clients that send the next ones about now. A single client is still
    /// reading its answer. The time limit lets the script's timers and other
    /// tasks run however many requests a look finds.
    fn looks_ahead(&self, state: &mut State) -> bool {
        if std::mem::take(&mut state.batch) < 2 || self.check(state).is_err() {
            return false;
        }
        let now = Instant::now();
        let turn = self.event_loop.turns();
        if state.ahead.0 != turn {
            state.ahead = (turn, None);
        }
        now - *state.ahead.1.get_or_insert(now) < LOOK_AHEAD
    }

    fn request_turn(&self, state: &mut State) {
        if !state.flush_requested {
            state.flush_requested = true;
            self.event_loop.before_poll(self.index.get());
        }
    }

    fn accept_connections(&self, state: &mut State) {
        loop {
            if state.live >= state.limits.server_connections {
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
            let deadline = after(state.limits.server_read_timeout);
            state.connections[slot] = Some(Box::new(Connection::new(socket, deadline)));
            state.live += 1;
            self.watch(state, deadline);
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
        state.output -= connection.counted;
        state.free.push(slot);
        state.live -= 1;
        // A writer may wait on this connection. It finds the connection gone.
        if connection.throttled {
            self.drained.notify_all();
        }
        for buffer in [
            &mut connection.out,
            &mut connection.stage,
            &mut connection.input,
        ] {
            release(buffer);
        }
        drop(connection);
        self.resume(state);
    }

    /// Continue work that waited for a connection slot or buffer space.
    fn resume(&self, state: &mut State) {
        if state.full && state.live < state.limits.server_connections {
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
                    if connection.blocked() {
                        // `proceed` reads on once the output has gone.
                        connection.readable = true;
                        return;
                    }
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
            // A short read emptied the socket, and the next change is still
            // to come, unless the peer has closed: then the end of its input
            // is already there to read. On Windows the poller reports nothing
            // further until a read has found the socket empty.
            connection.readable = count == SCRATCH || connection.half_closed || cfg!(windows);
            if connection.phase == Phase::Lingering {
                if !connection.readable {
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
                let deadline = after(state.limits.server_read_timeout);
                connection.deadline = deadline;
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
                    if !framing.is_empty() {
                        // The body has its own time to arrive.
                        let deadline = after(state.limits.server_read_timeout);
                        connection.deadline = deadline;
                        self.watch(state, deadline);
                    }
                    let Some(connection) = state.connections[slot].as_mut() else {
                        return;
                    };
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
        let mut progressed = false;
        // Readiness is reported once per change, so a socket that refused a
        // write is left alone until it reports room again.
        while connection.writable && connection.sent < connection.out.len() {
            match connection.socket.write(&connection.out[connection.sent..]) {
                Ok(0) => {
                    self.close_connection(state, slot);
                    return false;
                }
                Ok(count) => {
                    connection.sent += count;
                    progressed = true;
                }
                Err(error) if would_block(&error) => connection.writable = false,
                Err(error) if interrupted(&error) => {}
                Err(_) => {
                    self.close_connection(state, slot);
                    return false;
                }
            }
        }
        if connection.blocked() {
            // The peer has this long to take more, counted from the last
            // bytes the socket accepted, in whatever phase the connection is.
            if progressed || connection.stall.is_none() {
                connection.held = send_queue(&connection.socket);
                connection.stall = after(state.limits.server_write_timeout);
                let stall = connection.stall;
                self.watch(state, stall);
            }
        } else {
            connection.stall = None;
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
                self.watch(state, Some(deadline));
                self.account(state, slot);
                self.read(state, slot);
                return state.connections[slot].is_some();
            }
            if connection.phase == Phase::Head && connection.deadline.is_none() {
                // The response has gone, so the wait for the next request
                // starts: for the rest of one that has begun to arrive, or
                // for the first bytes of another.
                let deadline = after(if connection.input.len() > connection.start {
                    state.limits.server_read_timeout
                } else {
                    state.limits.server_idle_timeout
                });
                connection.deadline = deadline;
                self.watch(state, deadline);
            }
        }
        self.account(state, slot);
        let Some(connection) = state.connections[slot].as_mut() else {
            return false;
        };
        if connection.throttled && connection.unsent() <= LOW_WATER {
            connection.throttled = false;
            self.drained.notify_all();
        }
        true
    }

    /// Whether the peer of a connection whose write timeout has passed took
    /// anything in that time. The socket reports room only now and then, so
    /// where the system can say how much it still holds for the peer, a
    /// smaller amount than before is progress. The timeout then runs from
    /// the last bytes the system sent: a peer that reads nothing still has
    /// room for a little of what the listener's last write left queued, and
    /// that is not a reason to give it the whole time again.
    fn taking(&self, state: &mut State, slot: usize, now: Instant) -> Option<Instant> {
        let timeout = state.limits.server_write_timeout;
        let connection = state.connections[slot].as_deref_mut()?;
        let held = send_queue(&connection.socket)?;
        if held >= connection.held? {
            return None;
        }
        connection.held = Some(held);
        let idle = since_sent(&connection.socket).unwrap_or_default();
        connection.stall = now
            .checked_sub(idle)
            .and_then(|sent| sent.checked_add(timeout))
            .filter(|stall| *stall > now);
        connection.stall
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
        // Later writes of this size go straight to the output.
        if connection.stage.capacity() > RETAINED_BUFFER {
            connection.stage = Vec::new();
        }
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
        state.batch += 1;
        state.serial = id >> SLOT_BITS;
        let Some(connection) = state.connections[slot].as_mut() else {
            return;
        };
        connection.exchange = state.serial;
        connection.phase = Phase::Pending;
        connection.active = true;
        connection.looks = 0;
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
        if !state.looking {
            state.looking = true;
            state.collect = Some(Instant::now() + COLLECT_FIRST);
            self.arm_timer(state);
        }
        self.resume(state);
    }

    /// Take up the connection's next request, once its output has gone.
    fn proceed(&self, state: &mut State, slot: usize) {
        let waiting = |connection: &Connection| {
            matches!(connection.phase, Phase::Head | Phase::Body) && !connection.blocked()
        };
        if !state.connections[slot].as_deref().is_some_and(waiting) {
            return;
        }
        // A pipelined request may already be buffered, or still in the socket.
        self.advance(state, slot);
        let unread = state.connections[slot]
            .as_deref()
            .is_some_and(|connection| connection.readable && waiting(connection));
        if unread {
            self.read(state, slot);
        }
    }

    /// Find exchanges whose handler dropped them: a request left without a
    /// response, or a response left without its end, as when a handler fails
    /// after it has responded. Luau frees their guards only when it collects,
    /// which a VM that allocates little rarely does. So an exchange that Luau
    /// has not touched for a while makes the listener run the collector, a
    /// slice at a time.
    ///
    /// An exchange that is still open after a run was not dropped before it,
    /// and waits twice as long for the next, up to a minute: a stream that
    /// its handler holds open costs a run ever more rarely. A run covers
    /// every open exchange, so a thousand held streams cost what one does.
    /// When a run for exchanges that had not been through one finds nothing
    /// dropped, handlers of that kind are taken to need the time, and new
    /// exchanges are left alone twice as long, until a run finds something
    /// or none is open. Returns whether to start a run.
    fn collect(&self, state: &mut State, now: Instant) -> bool {
        if !state.collect.is_some_and(|at| at <= now) {
            return false;
        }
        if std::mem::take(&mut state.passed) {
            for kind in 0..2 {
                if state.reaped {
                    state.patience[kind] = COLLECT_FIRST;
                } else if state.probing[kind] {
                    state.patience[kind] = (state.patience[kind] * 2).min(COLLECT_LIMIT);
                }
            }
            state.probing = [false; 2];
        }
        let kind = |connection: &Connection| match connection.phase {
            Phase::Pending => Some(0),
            Phase::Staged | Phase::Streaming => Some(1),
            _ => None,
        };
        // On a large heap a run takes seconds, and an exchange that has been
        // through one waits several times that for the next.
        let (patience, rest) = (state.patience, state.ran * COLLECT_REST);
        let wait = |connection: &Connection, kind: usize| {
            let wait = (patience[kind] * (1 << connection.looks)).min(COLLECT_LIMIT);
            now.checked_add(if connection.looks > 0 {
                wait.max(rest)
            } else {
                wait
            })
        };
        let resting = state.cycles == 0;
        let mut open = [false; 2];
        let mut probing = [false; 2];
        let mut due = false;
        for connection in state.connections.iter_mut().flatten() {
            let Some(kind) = kind(connection) else {
                continue;
            };
            open[kind] = true;
            if std::mem::take(&mut connection.active) || resting && connection.look.is_none() {
                connection.look = wait(connection, kind);
            } else if resting && connection.look.is_some_and(|look| look <= now) {
                due = true;
                probing[kind] |= connection.looks == 0;
            }
        }
        let mut next: Option<Instant> = None;
        for connection in state.connections.iter_mut().flatten() {
            if kind(connection).is_none() {
                continue;
            }
            if due {
                if connection.look.is_some_and(|look| look <= now) {
                    connection.looks = (connection.looks + 1).min(COLLECT_LOOKS);
                }
                // The wait for the next look starts when the run ends.
                connection.look = None;
            }
            next = [next, connection.look].into_iter().flatten().min();
        }
        if due {
            state.probing = probing;
            state.reaped = false;
            state.began = Some(now);
        }
        for kind in 0..2 {
            if !open[kind] {
                state.patience[kind] = COLLECT_FIRST;
            }
        }
        // An exchange that falls due during a run waits for the next look.
        let soon = now + COLLECT_FIRST;
        state.collect = next.map(|next| next.max(soon));
        state.looking = state.collect == Some(soon);
        due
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
        if self.turn_over(state) {
            return Ok(None);
        }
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

    /// Start the response to a pending exchange. `lines` holds the handler's
    /// field lines, already checked, so nothing here can fail half way.
    fn start(&self, state: &mut State, id: u64, status: StatusCode, lines: &Lines) -> bool {
        // A handler that sets its own Date is not given a second one.
        let date = (!lines.dated).then(|| state.date());
        // The status line and the date take less than two framings.
        self.shed(state, lines.text.len() + 2 * FRAMING);
        let Some((slot, connection)) = state.exchange(id) else {
            return false;
        };
        if connection.phase != Phase::Pending {
            return false;
        }
        push_status(&mut connection.out, status);
        if let Some(date) = date {
            connection.out.extend_from_slice(b"date: ");
            connection.out.extend_from_slice(&date);
            connection.out.extend_from_slice(b"\r\n");
        }
        connection.out.extend_from_slice(&lines.text);
        connection.phase = Phase::Staged;
        connection.active = true;
        connection.chunked = false;
        connection.bodiless = connection.head.is_head
            || matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED);
        self.account(state, slot);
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
        if self.start(state, id, status, &lines) {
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
        let limit = state.limits.server_output_buffer;
        let room = limit.saturating_sub(state.output);
        let Some((mut slot, mut connection)) = state.exchange(id) else {
            return Written::Closed;
        };
        if !matches!(connection.phase, Phase::Staged | Phase::Streaming) {
            return Written::Closed;
        }
        if data.is_empty() || connection.bodiless {
            return Written::Accepted(data.len());
        }
        connection.active = true;
        let unsent = connection.unsent();
        // A writer waits for its own peer and for no other. While the socket
        // takes what it is offered, that is never. Once it has refused, the
        // connection may hold the high-water mark scaled by the share of the
        // listener's limit that is free, so peers that read slowly, however
        // many, leave room between them for those that read.
        let most = if connection.writable || !connection.blocked() {
            HIGH_WATER
        } else {
            HIGH_WATER.min(room / (limit / HIGH_WATER).max(1))
        };
        if unsent >= most {
            connection.throttled = true;
            return Written::Full;
        }
        let data = &data[..data.len().min(most - unsent)];
        // What the listener's count grows by: the data and its framing, and
        // a response head that has not been offered to the socket yet.
        let more = (unsent + data.len() + FRAMING).saturating_sub(connection.counted);
        if more > room {
            self.shed(state, more);
            // This connection may be among those closed.
            match state.exchange(id) {
                Some(found) => (slot, connection) = found,
                None => return Written::Closed,
            }
        }
        // Room for the data, what is staged, and the framing of both.
        connection.reclaim(connection.stage.len() + data.len() + 64);
        if connection.phase == Phase::Staged {
            connection.stage.extend_from_slice(data);
            if connection.stage.len() <= STAGE_LIMIT {
                self.account(state, slot);
                return Written::Accepted(data.len());
            }
            self.commit(connection);
        } else if data.len() < COALESCE {
            // Short writes share a chunk, framed when enough have gathered
            // or when the task waits.
            connection.stage.extend_from_slice(data);
            if connection.stage.len() >= STAGE_LIMIT {
                connection.frame();
            }
        } else {
            connection.frame();
            if connection.chunked {
                push_chunk(&mut connection.out, data);
            } else {
                connection.out.extend_from_slice(data);
            }
        }
        if connection.out.len() - connection.sent >= STAGE_LIMIT {
            if !self.send(state, slot) {
                return Written::Closed;
            }
        } else {
            self.account(state, slot);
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
                None => continue,
            }
            state.reaped = true;
        }
    }

    /// End a response, and send it with those held for it.
    fn complete(&self, state: &mut State, id: u64) {
        self.end(state, id);
        // Requests that arrived together are answered together. A response
        // written while its peer is still asleep wakes that peer, which costs
        // more than the write, and then every later response of the turn
        // wakes it again. So while the handler has more requests to take,
        // a finished response waits for the last of them, or for the loop's
        // next turn if the handler stops to wait first.
        if state.front().is_none() {
            self.flush_finished(state);
        }
    }

    /// Frame the end of a response and leave it for the next flush.
    fn end(&self, state: &mut State, id: u64) {
        // The end of a response needs room like the rest of it.
        let more = state.exchange(id).map(|(_, connection)| {
            (connection.unsent() + FRAMING).saturating_sub(connection.counted)
        });
        if let Some(more) = more {
            self.shed(state, more);
        }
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
                connection.frame();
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
        // The wait for the next request starts when this response has gone.
        // Until then the write timeout is the connection's only limit.
        connection.deadline = None;
        connection.phase = if connection.keep_alive {
            Phase::Head
        } else {
            Phase::Closing
        };
        // While the response is held it counts toward the listener's limit.
        self.account(state, slot);
        self.request_flush(state, slot);
        state.finished.push(slot);
    }

    /// Send the finished responses, and take up the next request of each
    /// connection, also of those that `shed` has sent already. A response
    /// that its handler is still writing waits for the loop's next turn, by
    /// when it may have its length.
    fn flush_finished(&self, state: &mut State) {
        // Nothing here ends another response, so the list stays as it is.
        for index in 0..state.finished.len() {
            let slot = state.finished[index];
            // The slot may have passed to another connection since.
            if matches!(&state.connections[slot], Some(connection) if connection.exchange == 0) {
                self.forward(state, slot);
            }
        }
        state.finished.clear();
    }

    /// Send what the connections marked by `request_flush` have gathered.
    fn flush_dirty(&self, state: &mut State) {
        // Nothing here marks another connection, so the list stays as it is.
        for index in 0..state.dirty.len() {
            let slot = state.dirty[index];
            let Some(connection) = state.connections[slot].as_mut() else {
                continue;
            };
            // The slot may have passed to another connection since.
            if !std::mem::take(&mut connection.dirty) {
                continue;
            }
            match connection.phase {
                Phase::Staged => self.commit(connection),
                Phase::Streaming => connection.frame(),
                _ => {}
            }
            if connection.blocked() {
                self.forward(state, slot);
            }
        }
        state.dirty.clear();
    }

    /// Send what a connection has ready. A response that has gone makes way
    /// for the connection's next request.
    fn forward(&self, state: &mut State, slot: usize) {
        if self.send(state, slot) {
            self.proceed(state, slot);
        }
    }

    fn close(&self) {
        let mut state = self.state.borrow_mut();
        if state.closed {
            return;
        }
        // Responses held for the rest of their batch are finished, and the
        // script may be too.
        self.flush_finished(&mut state);
        state.closed = true;
        // The provider can open another listener from here on.
        state.permit = None;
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
        // Every other list of slots goes with the connections. A script can
        // still answer an exchange it took earlier, and learns it is closed.
        state.queue.clear();
        state.stalled.clear();
        state.dirty.clear();
        state.finished.clear();
        state.free.clear();
        state.live = 0;
        state.buffered = 0;
        state.output = 0;
        drop(state);
        self.event_loop.remove(self.index.get());
        self.accept.notify_all();
        self.drained.notify_all();
    }
}

/// Run Luau's collector for one slice. Returns whether it finished a cycle.
fn collect_slice(lua: &Lua) -> mlua::Result<bool> {
    let started = Instant::now();
    loop {
        // Each step is a few kilobytes of work, so the clock is read only
        // now and then.
        for _ in 0..32 {
            if lua.gc_step()? {
                return Ok(true);
            }
        }
        if started.elapsed() >= COLLECT_SLICE {
            return Ok(false);
        }
    }
}

/// Give the memory of a large buffer that is about to be freed back to the
/// system. An allocator keeps freed blocks of this size for reuse, so what
/// a listener held for peers that have gone would otherwise stay resident
/// until as many came again.
#[cfg(target_os = "linux")]
fn release(buffer: &mut Vec<u8>) {
    const PAGE: usize = 4096;
    if buffer.capacity() < RELEASE {
        return;
    }
    buffer.clear();
    let range = buffer.spare_capacity_mut().as_mut_ptr_range();
    // Whole pages inside the buffer. A larger system page fails the call.
    let start = (range.start as usize).next_multiple_of(PAGE);
    let end = range.end as usize / PAGE * PAGE;
    if start < end {
        // SAFETY: the pages lie within an allocation that `buffer` owns and
        // holds no initialised element of. Dropping the contents of unused
        // capacity leaves it as valid as it was.
        unsafe { libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED) };
    }
}

#[cfg(not(target_os = "linux"))]
fn release(_: &mut Vec<u8>) {}

/// The moment `limit` from now, or none when that is beyond the clock.
fn after(limit: Duration) -> Option<Instant> {
    Instant::now().checked_add(limit)
}

/// How many bytes the system holds for the peer: those it has not sent and
/// those the peer has not acknowledged. None where it cannot say.
#[cfg(target_os = "linux")]
fn send_queue(socket: &TcpStream) -> Option<usize> {
    use std::os::fd::AsRawFd;
    let mut held: libc::c_int = 0;
    // SAFETY: the descriptor is open for as long as `socket` is borrowed, and
    // `TIOCOUTQ` on a socket writes one `int` through the pointer.
    let result = unsafe { libc::ioctl(socket.as_raw_fd(), libc::TIOCOUTQ, &mut held) };
    (result == 0).then_some(held as usize)
}

#[cfg(not(target_os = "linux"))]
fn send_queue(_: &TcpStream) -> Option<usize> {
    None
}

/// How long ago the system last sent the peer response bytes. A probe of a
/// peer that has no room carries none, so it does not count.
#[cfg(target_os = "linux")]
fn since_sent(socket: &TcpStream) -> Option<Duration> {
    use std::os::fd::AsRawFd;
    let mut info = std::mem::MaybeUninit::<libc::tcp_info>::zeroed();
    let mut size = size_of::<libc::tcp_info>() as libc::socklen_t;
    // SAFETY: the descriptor is open for as long as `socket` is borrowed, and
    // `TCP_INFO` writes at most `size` bytes of plain integers through the
    // pointer, over a value that is valid when zeroed.
    let info = unsafe {
        let result = libc::getsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_INFO,
            info.as_mut_ptr().cast(),
            &mut size,
        );
        (result == 0).then(|| info.assume_init())
    };
    info.map(|info| Duration::from_millis(info.tcpi_last_data_sent.into()))
}

#[cfg(not(target_os = "linux"))]
fn since_sent(_: &TcpStream) -> Option<Duration> {
    None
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
        let Some(Some(connection)) = state.connections.get_mut(slot) else {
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
        connection.half_closed |= readiness.closed;
        // A socket that reports an end or an error says nothing further
        // about room, so a write finds out what became of it.
        if readiness.writable || readiness.closed {
            connection.writable = true;
            if !self.send(state, slot) {
                return;
            }
            self.proceed(state, slot);
        }
        if readiness.readable || readiness.closed {
            self.read(state, slot);
        }
    }

    fn expired(&self, now: Instant) {
        let mut borrowed = self.state.borrow_mut();
        let state = &mut *borrowed;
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
                let Some(connection) = state.connections[slot].as_deref() else {
                    continue;
                };
                let (deadline, stall, phase) =
                    (connection.deadline, connection.stall, connection.phase);
                if stall.is_some_and(|stall| stall <= now) {
                    match self.taking(state, slot, now) {
                        Some(stall) => next = Some(next.map_or(stall, |next| next.min(stall))),
                        // The peer stopped taking the response.
                        None => self.close_connection(state, slot),
                    }
                } else if deadline.is_some_and(|deadline| deadline <= now) {
                    if phase == Phase::Body {
                        self.reject(state, slot, StatusCode::REQUEST_TIMEOUT);
                    } else {
                        self.close_connection(state, slot);
                    }
                } else if let Some(earliest) = [deadline, stall].into_iter().flatten().min() {
                    next = Some(next.map_or(earliest, |next| next.min(earliest)));
                }
            }
            // Closing a connection can arm a deadline of its own, such as
            // the linger after a rejected request. Keep the earlier one.
            let next = next.map(|next| next.max(now + SWEEP_INTERVAL));
            state.sweep = [state.sweep, next].into_iter().flatten().min();
        }
        if self.collect(state, now) {
            state.cycles = COLLECT_CYCLES;
            state.slice = Some(now);
        }
        let due = state.slice.is_some_and(|slice| slice <= now);
        if !due {
            return self.arm_timer(state);
        }
        // Dropped guards report through `abandoned`, which the flush before
        // the next poll answers. The collector runs without the state lent.
        drop(borrowed);
        let finished = self.lua.try_upgrade().map(|lua| collect_slice(&lua));
        let mut state = self.state.borrow_mut();
        match finished {
            Some(Ok(finished)) => state.cycles = state.cycles.saturating_sub(finished.into()),
            // Without the collector there is nothing more to try.
            Some(Err(_)) | None => state.cycles = 0,
        }
        if state.cycles == 0 {
            // The next look says what the run found and who waits how long.
            state.passed = true;
            if let Some(began) = state.began.take() {
                state.ran = began.elapsed();
            }
            state.collect = Some(Instant::now());
            state.looking = true;
        }
        state.slice = (state.cycles > 0 && !state.closed).then(|| Instant::now() + COLLECT_PAUSE);
        self.arm_timer(&state);
    }

    fn flush(&self) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        if state.closed {
            return;
        }
        self.reap(state);
        state.flush_requested = false;
        self.flush_finished(state);
        self.flush_dirty(state);
        state.turn = None;
        if std::mem::take(&mut state.paused) {
            self.accept.notify_all();
        }
        // The framing that the flush added is counted only now.
        self.shed(state, 0);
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
    table.raw_set("seal", direct::sealer(lua)?)?;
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
    limits: HttpLimits,
    (owner, port): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let mut limits = limits;
    limits.server_connections = limits
        .server_connections
        .clamp(1, EventLoop::MAX_SUB.min(1 << SLOT_BITS) - 1);
    let port = listen_port(port)?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    InterruptHandle::check_active()?;
    let listener = bind_loopback(port)?;
    // Accepted connections take their buffer size from the listener.
    let _ = socket2::SockRef::from(&listener).set_send_buffer_size(SEND_BUFFER);
    let addr = listener
        .local_addr()
        .map_err(|error| HttpError::lua("listen", error))?;
    let event_loop = EventLoop::current().map_err(|error| HttpError::lua("runtime", error))?;
    let server = Rc::new(Server {
        event_loop: event_loop.clone(),
        lua: lua.weak(),
        index: Cell::new(0),
        state: RefCell::new(State {
            listener: None,
            connections: Vec::new(),
            free: Vec::new(),
            live: 0,
            limits,
            queue: VecDeque::new(),
            buffered: 0,
            stalled: Vec::new(),
            dirty: Vec::new(),
            finished: Vec::new(),
            flush_requested: false,
            turn: None,
            paused: false,
            batch: 0,
            ahead: (0, None),
            output: 0,
            full: false,
            failure: None,
            closed: false,
            serial: 0,
            sweep: None,
            accept_retry: None,
            collect: None,
            looking: false,
            patience: [COLLECT_FIRST; 2],
            probing: [false; 2],
            passed: false,
            reaped: false,
            began: None,
            ran: Duration::ZERO,
            cycles: 0,
            slice: None,
            date: (u64::MAX, [0; 29]),
            scratch: Box::new([0; SCRATCH]),
            permit: Some(permit),
        }),
        accept: Signal::default(),
        drained: Signal::default(),
        abandoned: RefCell::default(),
        lines: Cell::default(),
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
thread_local! {
    /// The most unsent response bytes a listener on this thread has held.
    static MOST_HELD: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn dates_use_the_fixed_http_format() {
        assert_eq!(&http_date(0), b"Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(&http_date(784_111_777), b"Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(&http_date(1_709_210_096), b"Thu, 29 Feb 2024 12:34:56 GMT");
        assert_eq!(&http_date(4_102_444_799), b"Thu, 31 Dec 2099 23:59:59 GMT");
    }

    #[test]
    fn field_lines_are_lower_case_and_refuse_what_the_listener_sets() {
        let mut lines = Lines::default();
        assert!(lines.push(b"X-Mixed_Case.1", b"Kept Case\t!"));
        assert!(!lines.dated);
        assert!(lines.push(b"DATE", b"today"));
        assert!(lines.dated);
        for (name, value) in [
            (b"".as_slice(), b"x".as_slice()),
            (b"Host", b"x"),
            (b"connection", b"close"),
            (b"Content-Length", b"1"),
            (b"Transfer-Encoding", b"chunked"),
            (b"upgrade", b"x"),
            (b"Trailer", b"x"),
            (b"bad name", b"x"),
            (b"bad:name", b"x"),
            (b"bad\0name", b"x"),
            (b"caf\xc3\xa9", b"x"),
            (b"x", b"line\nbreak"),
            (b"x", b"carriage\rreturn"),
            (b"x", b"delete\x7f"),
        ] {
            assert!(!lines.push(name, value), "{name:?}: {value:?}");
        }
        assert_eq!(
            lines.text,
            b"x-mixed_case.1: Kept Case\t!\r\ndate: today\r\n"
        );
        lines.clear();
        assert!(lines.text.is_empty() && !lines.dated);
        assert!(lines.push(b"dated", b"no"));
        assert!(!lines.dated);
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

    #[cfg(target_os = "linux")]
    #[test]
    fn a_large_buffer_gives_its_pages_back_before_it_is_freed() {
        const PAGE: usize = 4096;
        let mut buffer = vec![1u8; 1 << 20];
        release(&mut buffer);
        assert!(buffer.is_empty());
        let start = (buffer.as_ptr() as usize).next_multiple_of(PAGE);
        let pages = (buffer.as_ptr() as usize + buffer.capacity()) / PAGE - start / PAGE;
        let mut resident = vec![0u8; pages];
        // SAFETY: the pages lie within the buffer's allocation, and the
        // system writes one byte for each of them.
        let result = unsafe { libc::mincore(start as *mut _, pages * PAGE, resident.as_mut_ptr()) };
        assert_eq!(result, 0);
        assert!(pages >= 254 && resident.iter().all(|page| page & 1 == 0));
        // A small buffer is cheaper to keep than to hand back.
        let mut small = vec![1u8; PAGE];
        release(&mut small);
        assert_eq!(small, [1u8; PAGE]);
    }

    /// Run `script` with a listener that may hold `limit` response bytes,
    /// and `peers` against it. The script calls `gather` to keep its thread
    /// until the peers send word that their requests are all there. Returns
    /// what `peers` does, and the most the listener held.
    fn most_held<T: Send + 'static>(
        limit: usize,
        script: &str,
        peers: impl FnOnce(std::net::SocketAddr, mpsc::Sender<()>) -> T + Send + 'static,
    ) -> mlua::Result<(T, usize)> {
        use std::thread;

        use crate::{InlineLanguage, Interrupted, load_inline, standard_context};

        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        interrupt.install_vm_hook(&lua);
        let ctx = standard_context(&lua, interrupt.clone())?;
        let limits = HttpLimits::default().with_server_output_buffer(limit);
        crate::install_http_with_limits(&lua, &ctx, None, limits)?;
        let (tell, told) = mpsc::channel::<String>();
        lua.globals().raw_set(
            "report",
            lua.create_function(move |_, url: String| tell.send(url).map_err(Error::external))?,
        )?;
        let (ready, gathered) = mpsc::channel::<()>();
        let patience = Duration::from_secs(60);
        lua.globals().raw_set(
            "gather",
            lua.create_function(move |_, ()| {
                gathered.recv_timeout(patience).map_err(Error::external)
            })?,
        )?;
        let script = load_inline(&lua, InlineLanguage::Luau, script)?;
        let stop = interrupt.clone();
        let peers = thread::spawn(move || {
            let url = told.recv().unwrap();
            let addr = url.strip_prefix("http://").unwrap().parse().unwrap();
            let result = peers(addr, ready);
            stop.request();
            result
        });
        let deadline = Instant::now() + 2 * patience;
        let ended = interrupt.run_until(deadline, || script.call::<()>(ctx));
        assert!(ended.is_err_and(|error| error.downcast_ref::<Interrupted>().is_some()));
        Ok((peers.join().unwrap(), MOST_HELD.get()))
    }

    fn ask(addr: std::net::SocketAddr) -> std::net::TcpStream {
        let mut peer = std::net::TcpStream::connect(addr).unwrap();
        peer.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
            .unwrap();
        peer
    }

    #[test]
    fn unsent_output_stays_within_the_listeners_limit() -> mlua::Result<()> {
        const LIMIT: usize = 1 << 20;
        // Every request is answered with a megabyte in ten-kilobyte writes.
        let script = r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    report(server.url)
    local block = string.rep("y", 10000)
    while true do
        local exchange = server.accept()
        scope.spawn(function()
            local writer = exchange.respond(200)
            for _ = 1, 100 do
                if not writer.write(block) then
                    break
                end
            end
            writer.close()
        end)
    end
end)
"#;
        let (taken, most) = most_held(LIMIT, script, |addr, _| {
            // Sixteen peers read nothing, and then two read all of it.
            let stalled: Vec<_> = (0..16).map(|_| ask(addr)).collect();
            std::thread::sleep(Duration::from_millis(300));
            let mut taken = 0;
            for _ in 0..2 {
                let mut response = Vec::new();
                ask(addr).read_to_end(&mut response).unwrap();
                taken += response.iter().filter(|&&byte| byte == b'y').count();
            }
            drop(stalled);
            taken
        })?;
        assert_eq!(taken, 2_000_000);
        assert!(most > LIMIT / 2 && most <= LIMIT, "held {most} bytes");
        Ok(())
    }

    #[test]
    fn responses_held_for_a_batch_stay_within_the_listeners_limit() -> mlua::Result<()> {
        const LIMIT: usize = 1 << 20;
        // Each response is all head, which no write has counted. The script
        // keeps the thread until the requests are all there.
        let script = r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    report(server.url)
    local fields = {{name = "x-pad", value = string.rep("y", 60000)}}
    server.accept().respond(204).close()
    gather()
    while true do
        server.accept().respond(204, fields).close()
    end
end)
"#;
        let (taken, most) = most_held(LIMIT, script, |addr, ready| {
            let read = |mut peer: std::net::TcpStream| {
                let mut response = Vec::new();
                peer.read_to_end(&mut response).unwrap();
                response.iter().filter(|&&byte| byte == b'y').count()
            };
            assert_eq!(read(ask(addr)), 0);
            let peers: Vec<_> = (0..40).map(|_| ask(addr)).collect();
            ready.send(()).unwrap();
            peers.into_iter().map(read).collect::<Vec<_>>()
        })?;
        assert_eq!(taken, [60_000; 40]);
        assert!(most > LIMIT / 2 && most <= LIMIT, "held {most} bytes");
        Ok(())
    }
}
