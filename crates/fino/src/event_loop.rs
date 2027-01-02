//! The readiness loop behind the standard task clock.
//!
//! Each VM thread owns one loop. A scope's scheduler blocks in it while no
//! task is due, so an idle script sleeps in the kernel until a timer, a socket
//! or another thread has work for it. Providers report that work through a
//! [`Signal`], which wakes the tasks that yielded it.

use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) use crate::signal::{Signal, WakeQueue};
use mio::{Events, Poll, Registry, Token, Waker, event::Event};

const WAKE: Token = Token(usize::MAX);
const SUB_BITS: u32 = usize::BITS / 2;
const SUB_MASK: usize = (1 << SUB_BITS) - 1;
const EVENT_BATCH: usize = 1024;
const MILLISECOND: Duration = Duration::from_millis(1);

/// What the operating system reported for one registered source.
#[derive(Clone, Copy)]
pub(crate) struct Readiness {
    pub(crate) readable: bool,
    pub(crate) writable: bool,
    /// The peer closed its sending side, or the source failed.
    pub(crate) closed: bool,
}

impl Readiness {
    fn new(event: &Event) -> Self {
        Self {
            readable: event.is_readable(),
            writable: event.is_writable(),
            closed: event.is_read_closed() || event.is_error(),
        }
    }
}

/// A provider's sources on the loop thread. Events can be stale or repeated,
/// so a handler treats them as hints and retries its own I/O.
pub(crate) trait Handler {
    fn ready(&self, sub: usize, readiness: Readiness);

    /// The time set with [`EventLoop::set_timer`] has passed.
    fn expired(&self, _now: Instant) {}

    /// Runs before the loop polls, after [`EventLoop::before_poll`] asked for it.
    fn flush(&self) {}
}

pub(crate) struct Shared {
    waker: Waker,
    // True while the loop thread may be blocked in the kernel.
    sleeping: AtomicBool,
}

impl Shared {
    pub(crate) fn wake(&self) {
        if self.sleeping.swap(false, Ordering::SeqCst) {
            let _ = self.waker.wake();
        }
    }
}

/// Ends the sleep of one thread's loop from another thread. The deadline
/// timer holds one for each running deadline. A thread can hand it out before
/// it has made its loop, and the loop joins it when it is created.
#[derive(Clone, Default)]
pub(crate) struct SleepWaker(Arc<OnceLock<Arc<Shared>>>);

impl SleepWaker {
    /// The waker for the calling thread's loop, whether or not it exists yet.
    /// `None` only while the thread is shutting down.
    pub(crate) fn current() -> Option<Self> {
        SLEEP_WAKER.try_with(Clone::clone).ok()
    }

    /// End the loop's current sleep, if it has one. Does nothing while the
    /// thread runs or has no loop.
    pub(crate) fn wake(&self) {
        if let Some(shared) = self.0.get() {
            shared.wake();
        }
    }
}

#[derive(Default)]
struct Handlers {
    entries: Vec<Option<Rc<dyn Handler>>>,
    free: Vec<usize>,
}

pub(crate) struct EventLoop {
    poll: RefCell<Poll>,
    events: RefCell<Events>,
    registry: Registry,
    handlers: RefCell<Handlers>,
    timers: RefCell<Vec<(usize, Instant)>>,
    flushes: RefCell<Vec<usize>>,
    /// How many turns the scheduler has given the loop.
    turns: Cell<u64>,
    shared: Arc<Shared>,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<EventLoop>>> = const { RefCell::new(None) };
    static SLEEP_WAKER: SleepWaker = SleepWaker::default();
    /// Makes this thread behave as if the system refused it a poller.
    #[cfg(test)]
    pub(crate) static UNAVAILABLE: Cell<bool> = const { Cell::new(false) };
}

impl EventLoop {
    /// The loop of the calling thread, created on first use.
    pub(crate) fn current() -> io::Result<Rc<Self>> {
        CURRENT.with_borrow_mut(|current| {
            if let Some(event_loop) = current {
                return Ok(event_loop.clone());
            }
            #[cfg(test)]
            if UNAVAILABLE.get() {
                return Err(io::Error::other("no poller in this test"));
            }
            let poll = Poll::new()?;
            let registry = poll.registry().try_clone()?;
            let waker = Waker::new(&registry, WAKE)?;
            let event_loop = Rc::new(Self {
                poll: RefCell::new(poll),
                events: RefCell::new(Events::with_capacity(EVENT_BATCH)),
                registry,
                handlers: RefCell::default(),
                timers: RefCell::default(),
                flushes: RefCell::default(),
                turns: Cell::new(0),
                shared: Arc::new(Shared {
                    waker,
                    sleeping: AtomicBool::new(false),
                }),
            });
            let _ = SLEEP_WAKER.try_with(|waker| waker.0.set(event_loop.shared.clone()));
            *current = Some(event_loop.clone());
            Ok(event_loop)
        })
    }

    /// What a queue keeps to end this loop's sleep.
    pub(crate) fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Reserve an identity for a provider's sources.
    pub(crate) fn add(&self, handler: Rc<dyn Handler>) -> usize {
        let mut handlers = self.handlers.borrow_mut();
        if let Some(index) = handlers.free.pop() {
            handlers.entries[index] = Some(handler);
            index
        } else {
            handlers.entries.push(Some(handler));
            handlers.entries.len() - 1
        }
    }

    pub(crate) fn remove(&self, index: usize) {
        let removed = {
            let mut handlers = self.handlers.borrow_mut();
            let removed = handlers.entries.get_mut(index).and_then(Option::take);
            if removed.is_some() {
                handlers.free.push(index);
            }
            removed
        };
        self.timers.borrow_mut().retain(|timer| timer.0 != index);
        self.flushes
            .borrow_mut()
            .retain(|pending| *pending != index);
        drop(removed);
    }

    /// The token for one source of a handler. `sub` is returned to
    /// [`Handler::ready`].
    pub(crate) fn token(index: usize, sub: usize) -> Token {
        // A value outside its half would name another handler's source.
        assert!(
            sub <= SUB_MASK && index < SUB_MASK,
            "event loop token out of range"
        );
        Token((index << SUB_BITS) | sub)
    }

    /// The largest `sub` a token can carry.
    pub(crate) const MAX_SUB: usize = SUB_MASK;

    /// Replace the handler's single timer.
    pub(crate) fn set_timer(&self, index: usize, at: Option<Instant>) {
        let mut timers = self.timers.borrow_mut();
        timers.retain(|timer| timer.0 != index);
        if let Some(at) = at {
            timers.push((index, at));
        }
    }

    /// Ask for one [`Handler::flush`] call before the loop next polls.
    pub(crate) fn before_poll(&self, index: usize) {
        self.flushes.borrow_mut().push(index);
    }

    fn handler(&self, index: usize) -> Option<Rc<dyn Handler>> {
        self.handlers.borrow().entries.get(index).cloned().flatten()
    }

    fn run_flushes(&self) {
        loop {
            let flushes = std::mem::take(&mut *self.flushes.borrow_mut());
            if flushes.is_empty() {
                break;
            }
            for index in flushes {
                if let Some(handler) = self.handler(index) {
                    handler.flush();
                }
            }
        }
    }

    fn deliver(&self, events: &Events) {
        for event in events {
            let token = event.token();
            // The caller of `turn` looks at its queue in any case.
            if token == WAKE {
                continue;
            }
            if let Some(handler) = self.handler(token.0 >> SUB_BITS) {
                handler.ready(token.0 & SUB_MASK, Readiness::new(event));
            }
        }
    }

    /// The number of the scheduler's last turn. It changes with each.
    pub(crate) fn turns(&self) -> u64 {
        self.turns.get()
    }

    /// Flush, and deliver what the sockets have by now, without giving the
    /// scheduler its turn. Timers wait for that. The caller limits how long it
    /// goes on like this, and holds nothing that a handler could need.
    pub(crate) fn look(&self) {
        let Ok(mut events) = self.events.try_borrow_mut() else {
            return;
        };
        self.run_flushes();
        let result = self
            .poll
            .borrow_mut()
            .poll(&mut events, Some(Duration::ZERO));
        if result.is_ok() {
            self.deliver(&events);
        }
    }

    /// Deliver pending work, waiting up to `timeout` for some to arrive.
    /// `pending` reports wake-ups that already reached the caller's queue.
    pub(crate) fn turn(&self, timeout: Duration, pending: impl Fn() -> bool) {
        // A handler never re-enters the loop. Skip the turn if a host does.
        let Ok(mut events) = self.events.try_borrow_mut() else {
            return;
        };
        self.turns.set(self.turns.get().wrapping_add(1));
        self.run_flushes();

        let mut timeout = timeout;
        let next_timer = self.timers.borrow().iter().map(|timer| timer.1).min();
        if let Some(next) = next_timer {
            timeout = timeout.min(next.saturating_duration_since(Instant::now()));
        }
        if !timeout.is_zero() {
            self.shared.sleeping.store(true, Ordering::SeqCst);
            if pending() {
                timeout = Duration::ZERO;
            }
        }
        // The poller rounds a timeout up to whole milliseconds on some
        // systems. Wait for the whole part and sleep through a final fraction.
        let whole = Duration::from_millis(timeout.as_millis().min(u64::MAX as u128) as u64);
        let fraction = if timeout < MILLISECOND {
            timeout
        } else {
            Duration::ZERO
        };
        let result = self.poll.borrow_mut().poll(&mut events, Some(whole));
        if result.is_ok() && events.is_empty() && !fraction.is_zero() {
            thread::sleep(fraction);
        }
        self.shared.sleeping.store(false, Ordering::SeqCst);
        // An interrupted wait returns no events. The caller checks its own
        // interrupt handle before the next turn.
        if result.is_ok() {
            self.deliver(&events);
        }
        drop(events);

        if next_timer.is_some() {
            let now = Instant::now();
            let due: Vec<usize> = {
                let mut timers = self.timers.borrow_mut();
                let due = timers
                    .iter()
                    .filter(|timer| timer.1 <= now)
                    .map(|timer| timer.0)
                    .collect();
                timers.retain(|timer| timer.1 > now);
                due
            };
            for index in due {
                if let Some(handler) = self.handler(index) {
                    handler.expired(now);
                }
            }
        }
    }
}

struct NotifyOnDrop(Signal);

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        self.0.notify_all();
    }
}

impl Signal {
    /// Run a worker's task and wake every waiter once it has gone, whether
    /// it finished or its worker was stopped. The task owns the channels its
    /// waiters read, so they close before the wake-up and a waiter that looks
    /// again sees that the worker has ended.
    pub(crate) async fn notify_after(self, task: impl Future<Output = ()>) {
        let _ended = NotifyOnDrop(self);
        {
            // The inner scope drops a stopped task before the wake-up.
            let task = task;
            task.await;
        }
    }
}

/// Ends the loop's sleep when an interruption is requested from another
/// thread or from a signal handler. The loop's caller then checks the handle.
#[cfg(unix)]
pub(crate) struct InterruptWatch {
    event_loop: Rc<EventLoop>,
    index: usize,
    descriptor: std::os::fd::OwnedFd,
}

#[cfg(unix)]
struct Requested(crate::InterruptHandle);

#[cfg(unix)]
impl Handler for Requested {
    fn ready(&self, _sub: usize, _readiness: Readiness) {
        // Read what was written so the next request is reported again.
        self.0.loop_wake().drain();
    }
}

#[cfg(unix)]
impl InterruptWatch {
    /// Watch `interrupt` on this thread's loop. Returns `None` when the
    /// system has no descriptor to spare, and the caller checks on a timer.
    pub(crate) fn new(interrupt: &crate::InterruptHandle) -> Option<Self> {
        use std::os::fd::AsRawFd;

        let event_loop = EventLoop::current().ok()?;
        let descriptor = interrupt.loop_wake().descriptor().ok()?;
        let index = event_loop.add(Rc::new(Requested(interrupt.clone())));
        let registered = event_loop.registry().register(
            &mut mio::unix::SourceFd(&descriptor.as_raw_fd()),
            EventLoop::token(index, 0),
            mio::Interest::READABLE,
        );
        if registered.is_err() {
            event_loop.remove(index);
            return None;
        }
        Some(Self {
            event_loop,
            index,
            descriptor,
        })
    }
}

#[cfg(unix)]
impl Drop for InterruptWatch {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;

        let _ = self
            .event_loop
            .registry()
            .deregister(&mut mio::unix::SourceFd(&self.descriptor.as_raw_fd()));
        self.event_loop.remove(self.index);
    }
}

/// Where no descriptor can carry the request, the caller checks on a timer.
#[cfg(not(unix))]
pub(crate) struct InterruptWatch;

#[cfg(not(unix))]
impl InterruptWatch {
    pub(crate) fn new(_interrupt: &crate::InterruptHandle) -> Option<Self> {
        None
    }
}

/// The signals of one watched descriptor.
#[derive(Default)]
struct Notices {
    readable: Signal,
    writable: Signal,
}

impl Notices {
    /// Report every change through one signal.
    #[cfg(unix)]
    fn joined(signal: &Signal) -> Self {
        Self {
            readable: signal.clone(),
            writable: signal.clone(),
        }
    }
}

impl Handler for Notices {
    fn ready(&self, _sub: usize, readiness: Readiness) {
        if readiness.readable || readiness.closed {
            self.readable.notify_all();
        }
        if readiness.writable || readiness.closed {
            self.writable.notify_all();
        }
    }

    fn expired(&self, _now: Instant) {
        self.readable.notify_all();
        self.writable.notify_all();
    }
}

/// Which changes of a descriptor a [`Watch`] reports.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Read,
    Write,
    Both,
}

/// Readiness signals for a descriptor that its owner reads and writes
/// without blocking. The loop reports each change once, so a task waits on a
/// signal only after the operation it wants reported that it would block.
///
/// The owner drops the watch before it closes the descriptor.
pub(crate) struct Watch {
    event_loop: Rc<EventLoop>,
    index: usize,
    notices: Rc<Notices>,
    #[cfg(unix)]
    descriptor: std::os::fd::RawFd,
}

impl Watch {
    /// Watch `source` on this thread's loop. Returns `None` where the
    /// platform or the descriptor cannot be watched, and the caller polls.
    #[cfg(unix)]
    pub(crate) fn new(source: &impl std::os::fd::AsRawFd, direction: Direction) -> Option<Self> {
        Self::open(source, direction, Notices::default())
    }

    /// Like [`Watch::new`], for a task that waits for one of several sources.
    /// Every change reaches `signal`, and so does the end of the watch.
    #[cfg(unix)]
    pub(crate) fn joined(
        source: &impl std::os::fd::AsRawFd,
        direction: Direction,
        signal: &Signal,
    ) -> Option<Self> {
        Self::open(source, direction, Notices::joined(signal))
    }

    #[cfg(unix)]
    fn open(
        source: &impl std::os::fd::AsRawFd,
        direction: Direction,
        notices: Notices,
    ) -> Option<Self> {
        use mio::{Interest, unix::SourceFd};

        let event_loop = EventLoop::current().ok()?;
        let notices = Rc::new(notices);
        let index = event_loop.add(notices.clone());
        let descriptor = source.as_raw_fd();
        let interest = match direction {
            Direction::Read => Interest::READABLE,
            Direction::Write => Interest::WRITABLE,
            Direction::Both => Interest::READABLE | Interest::WRITABLE,
        };
        let registered = event_loop.registry().register(
            &mut SourceFd(&descriptor),
            EventLoop::token(index, 0),
            interest,
        );
        if registered.is_err() {
            event_loop.remove(index);
            return None;
        }
        Some(Self {
            event_loop,
            index,
            notices,
            descriptor,
        })
    }

    #[cfg(not(unix))]
    pub(crate) fn new<T>(_source: &T, _direction: Direction) -> Option<Self> {
        None
    }

    /// Fires when the descriptor may be readable, or was closed.
    pub(crate) fn readable(&self) -> Signal {
        self.notices.readable.clone()
    }

    /// Fires when the descriptor may be writable, or was closed.
    pub(crate) fn writable(&self) -> Signal {
        self.notices.writable.clone()
    }

    /// Wake the waiting tasks now: the owner stopped an operation before the
    /// descriptor would block, so the loop has no change to report.
    pub(crate) fn retry(&self) {
        self.notices.expired(Instant::now());
    }

    /// Wake the waiting tasks after `delay`, to retry an operation that
    /// waits on something the loop does not watch.
    pub(crate) fn retry_after(&self, delay: Duration) {
        self.event_loop
            .set_timer(self.index, Some(Instant::now() + delay));
    }

    /// Wake the waiting tasks if the descriptor is ready in a direction
    /// `wanted` accepts. Use this after stopping short of a blocked read or
    /// write, when the loop may already have reported the last change.
    #[cfg(unix)]
    pub(crate) fn recheck(&self, wanted: impl FnOnce(bool, bool) -> bool) {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        // SAFETY: the owner keeps the descriptor open while the watch lives.
        let descriptor = unsafe { std::os::fd::BorrowedFd::borrow_raw(self.descriptor) };
        let mut state = [PollFd::new(&descriptor, PollFlags::IN | PollFlags::OUT)];
        let ready = match poll(&mut state, Some(&Timespec::default())) {
            Ok(_) => state[0].revents(),
            Err(_) => PollFlags::ERR,
        };
        let failed = ready.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL);
        if failed
            || wanted(
                ready.contains(PollFlags::IN),
                ready.contains(PollFlags::OUT),
            )
        {
            self.retry();
        }
    }

    #[cfg(not(unix))]
    pub(crate) fn recheck(&self, _wanted: impl FnOnce(bool, bool) -> bool) {
        self.retry();
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = self
            .event_loop
            .registry()
            .deregister(&mut mio::unix::SourceFd(&self.descriptor));
        self.event_loop.remove(self.index);
        // Whoever waits finds the descriptor closed.
        self.retry();
    }
}

/// Fires a signal at a set time, for a task that also waits for the signal's
/// other sources.
#[cfg(unix)]
pub(crate) struct Alarm {
    event_loop: Rc<EventLoop>,
    index: usize,
}

#[cfg(unix)]
impl Alarm {
    /// Returns `None` when this thread has no loop.
    pub(crate) fn new(signal: &Signal) -> Option<Self> {
        let event_loop = EventLoop::current().ok()?;
        let index = event_loop.add(Rc::new(Notices::joined(signal)));
        Some(Self { event_loop, index })
    }

    /// Replace the time that was set before.
    pub(crate) fn set(&self, at: Option<Instant>) {
        self.event_loop.set_timer(self.index, at);
    }
}

#[cfg(unix)]
impl Drop for Alarm {
    fn drop(&mut self) {
        self.event_loop.remove(self.index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_wakes_one_waiter_and_remembers_an_event_without_one() -> io::Result<()> {
        let queue = WakeQueue::new();
        let signal = Signal::default();
        signal.notify();
        assert!(signal.arm(&queue, 1), "the earlier event is delivered once");
        assert!(!signal.arm(&queue, 2));
        assert!(!signal.arm(&queue, 3));
        signal.disarm(&queue, 2);
        signal.notify();
        assert_eq!(queue.fired(), [3]);
        signal.notify();
        signal.clear();
        assert!(!signal.arm(&queue, 4), "a cleared event is forgotten");
        signal.notify_all();
        assert_eq!(queue.fired(), [3, 4]);
        Ok(())
    }

    #[test]
    fn another_thread_ends_a_blocked_turn() -> io::Result<()> {
        let event_loop = EventLoop::current()?;
        let queue = WakeQueue::new();
        let signal = Signal::default();
        assert!(!signal.arm(&queue, 7));
        let remote = signal.clone();
        let sender = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            remote.notify();
        });
        let started = Instant::now();
        while queue.is_empty() {
            event_loop.turn(Duration::from_secs(30), || !queue.is_empty());
        }
        sender.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(queue.fired(), [7]);
        Ok(())
    }

    #[test]
    fn a_short_timeout_returns_close_to_its_deadline() -> io::Result<()> {
        let event_loop = EventLoop::current()?;
        // Take the best of a few attempts so a loaded machine cannot fail it.
        let best = (0..20)
            .map(|_| {
                let started = Instant::now();
                event_loop.turn(Duration::from_micros(2500), || false);
                event_loop.turn(
                    Duration::from_micros(2500).saturating_sub(started.elapsed()),
                    || false,
                );
                started.elapsed()
            })
            .min()
            .unwrap();
        // Never early. How late depends on the system's timer granularity
        // and load, so the upper bound only rules out a lost wake-up.
        assert!(best >= Duration::from_micros(2500), "{best:?}");
        assert!(best < Duration::from_millis(100), "{best:?}");
        Ok(())
    }

    // TEMPORARY (#430): measurements for the Windows job. Remove before review.
    #[cfg(windows)]
    fn timer_resolution() -> String {
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtQueryTimerResolution(coarsest: *mut u32, finest: *mut u32, now: *mut u32) -> i32;
        }
        let (mut coarsest, mut finest, mut now) = (0u32, 0u32, 0u32);
        // SAFETY: the call only writes the three values it is given.
        let status = unsafe { NtQueryTimerResolution(&mut coarsest, &mut finest, &mut now) };
        format!("status {status}, coarsest {coarsest}, finest {finest}, current {now} (100ns)")
    }

    #[cfg(not(windows))]
    fn timer_resolution() -> String {
        "not Windows".to_string()
    }

    /// One line for `(elapsed, asked)` samples, in microseconds.
    fn stats(name: &str, samples: &[(Duration, Duration)]) -> String {
        if samples.is_empty() {
            return format!("{name}: n=0\n");
        }
        let micros = |d: Duration| d.as_secs_f64() * 1e6;
        let mut sorted: Vec<Duration> = samples.iter().map(|sample| sample.0).collect();
        sorted.sort();
        let at = |q: usize| micros(sorted[(sorted.len() - 1) * q / 100]);
        let early: Vec<Duration> = samples
            .iter()
            .filter(|(elapsed, asked)| elapsed < asked)
            .map(|(elapsed, asked)| *asked - *elapsed)
            .collect();
        format!(
            "{name}: n={} min={:.1} p1={:.1} p50={:.1} p99={:.1} max={:.1} early={} worst={:.1}\n",
            samples.len(),
            at(0),
            at(1),
            at(50),
            at(99),
            at(100),
            early.len(),
            early.iter().max().map_or(0.0, |d| micros(*d)),
        )
    }

    fn measure_raw(report: &mut String) -> io::Result<()> {
        const SAMPLES: usize = 500;
        let mut poll = Poll::new()?;
        let _waker = Waker::new(poll.registry(), WAKE)?;
        let mut events = Events::with_capacity(8);
        for asked in [
            Duration::from_millis(1),
            Duration::from_millis(2),
            Duration::ZERO,
        ] {
            let mut samples = Vec::new();
            let mut with_events = 0;
            for _ in 0..SAMPLES {
                let started = Instant::now();
                poll.poll(&mut events, Some(asked))?;
                samples.push((started.elapsed(), asked));
                with_events += usize::from(!events.is_empty());
            }
            report.push_str(&stats(&format!("mio poll {asked:?}"), &samples));
            report.push_str(&format!("  polls with events: {with_events}\n"));
        }
        for asked in [100, 500, 900].map(Duration::from_micros) {
            let samples: Vec<_> = (0..SAMPLES)
                .map(|_| {
                    let started = Instant::now();
                    thread::sleep(asked);
                    (started.elapsed(), asked)
                })
                .collect();
            report.push_str(&stats(&format!("thread::sleep {asked:?}"), &samples));
        }
        Ok(())
    }

    fn measure_turns(report: &mut String) -> io::Result<()> {
        const SAMPLES: usize = 1000;
        let asked = Duration::from_micros(2500);
        let event_loop = EventLoop::current()?;
        let (mut first, mut left) = (Vec::new(), Vec::new());
        let (mut none, mut sleep, mut poll, mut poll_whole) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut total, mut after_none, mut after_sleep, mut after_poll) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..SAMPLES {
            let started = Instant::now();
            event_loop.turn(asked, || false);
            let one = started.elapsed();
            let remaining = asked.saturating_sub(started.elapsed());
            let again = Instant::now();
            event_loop.turn(remaining, || false);
            let two = again.elapsed();
            let sum = (started.elapsed(), asked);
            first.push((one, asked));
            left.push((remaining, Duration::ZERO));
            total.push(sum);
            if remaining.is_zero() {
                none.push((two, remaining));
                after_none.push(sum);
            } else if remaining < MILLISECOND {
                sleep.push((two, remaining));
                after_sleep.push(sum);
            } else {
                poll.push((two, remaining));
                let whole = Duration::from_millis(remaining.as_millis() as u64);
                poll_whole.push((two, whole));
                after_poll.push(sum);
            }
        }
        report.push_str(&stats("turn 1 (2500us)", &first));
        let first_whole: Vec<_> = first
            .iter()
            .map(|sample| (sample.0, Duration::from_millis(2)))
            .collect();
        report.push_str(&stats("turn 1 vs its whole 2ms", &first_whole));
        report.push_str(&stats("remaining passed to turn 2", &left));
        report.push_str(&stats("turn 2, nothing left", &none));
        report.push_str(&stats("turn 2, sleep branch (<1ms), vs remaining", &sleep));
        report.push_str(&stats("turn 2, poll branch (>=1ms), vs remaining", &poll));
        report.push_str(&stats(
            "turn 2, poll branch (>=1ms), vs whole ms",
            &poll_whole,
        ));
        report.push_str(&stats("sum, nothing left", &after_none));
        report.push_str(&stats("sum, after sleep branch", &after_sleep));
        report.push_str(&stats("sum, after poll branch", &after_poll));
        report.push_str(&stats("sum, all", &total));
        Ok(())
    }

    #[cfg(feature = "host")]
    fn measure_script(report: &mut String) -> mlua::Result<()> {
        let lua = mlua::Lua::new();
        let ctx = crate::standard_context(&lua, crate::InterruptHandle::default())?;
        let origin = Instant::now();
        let micros = lua.create_function(move |_, ()| Ok(origin.elapsed().as_secs_f64() * 1e6))?;
        let lines: String = crate::load_inline(
            &lua,
            crate::InlineLanguage::Luau,
            r#"
local ctx, micros = ...
local task = require("@fino/task")
local out = {}
local function measure(name: string, ms: number, wait: () -> number)
    local asked = ms / 1000
    local byClock, byInstant, worstClock, worstInstant = 0, 0, 0, 0
    for _ = 1, 400 do
        local before = micros()
        local waited = wait()
        local real = micros() - before
        if waited < asked then
            byClock += 1
            worstClock = math.max(worstClock, (asked - waited) * 1e9)
        end
        if real < ms * 1000 then
            byInstant += 1
            worstInstant = math.max(worstInstant, ms * 1000 - real)
        end
    end
    table.insert(out, `{name} {ms}ms: n=400 early by task clock={byClock} worst={worstClock}ns; early by Instant={byInstant} worst={worstInstant}us`)
end
for _, ms in {1.5, 2.5, 4.5} do
    task.scope(ctx, function(scope)
        measure("scope.wait", ms, function()
            return scope.wait(ms / 1000)
        end)
    end)
    measure("clock.wait_until", ms, function()
        local started = ctx.task.now()
        ctx.task.wait_until(started + ms / 1000)
        return ctx.task.now() - started
    end)
end
return table.concat(out, "\n")
"#,
        )?
        .call((ctx, micros))?;
        report.push_str(&lines);
        report.push('\n');
        Ok(())
    }

    #[test]
    #[cfg(feature = "host")]
    fn zz_temporary_measure_short_waits() -> Result<(), Box<dyn std::error::Error>> {
        if !cfg!(windows) {
            return Ok(());
        }
        let mut report = String::new();
        // The first round runs beside the other tests, the second after them.
        for (round, pause) in [("beside other tests", 0), ("after 60s", 60)] {
            thread::sleep(Duration::from_secs(pause));
            report.push_str(&format!(
                "== {round}; timer resolution: {}\n",
                timer_resolution()
            ));
            measure_raw(&mut report)?;
            measure_turns(&mut report)?;
            measure_script(&mut report)?;
        }
        panic!("#430 measurements\n{report}");
    }
}
