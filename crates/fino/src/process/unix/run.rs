//! `ctx.process.run`: one program, its pipes, its limits and its end.
//!
//! A [`Run`] goes on in turns that do not wait. A call outside a task sleeps
//! between the turns itself and holds up the script. In a task, the event loop
//! says when the next turn is worth taking, and other tasks run until then.
use super::{
    DRAIN, DRAIN_CHUNKS, OwnedChild, PIPE_CHUNK, TICK, command, drain,
    launch::{Group, Stdio},
    live::{ExitWatch, start},
    nonblocking, poll_interval, read, status, stdio,
};
use crate::{
    InterruptHandle,
    event_loop::{Alarm, Direction, Signal, Watch},
    process::{Capture, LimitMode, Operation, ProcessError, Request},
    task_resources::{Registration, ResourceOwner},
};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::fd::{AsFd, AsRawFd},
    process::{ChildStderr, ChildStdin, ChildStdout},
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{AnyUserData, Error, ErrorContext, Lua, Table};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// Fino's end of one of the program's streams.
struct Pipe<T> {
    // Declared first, so the watch ends before the descriptor closes.
    watch: Option<Watch>,
    file: T,
}

impl<T: AsFd + AsRawFd> Pipe<T> {
    fn new(file: T) -> Self {
        Self { watch: None, file }
    }

    /// Report changes to `signal`. Returns whether the loop does that.
    fn watch(&mut self, direction: Direction, signal: &Signal) -> bool {
        self.watch = Watch::joined(&self.file, direction, signal);
        self.watch.is_some()
    }
}

impl<T: Read> Read for Pipe<T> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

enum Failure {
    /// A limit, a deadline or the system.
    Process(ProcessError),
    /// The script is being stopped.
    Script(Error),
}

impl From<ProcessError> for Failure {
    fn from(error: ProcessError) -> Self {
        Self::Process(error)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Process(ProcessError::io("io", error))
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Script(error)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Running,
    /// The call has failed or was cancelled. The group may have time to end.
    Stopping,
    /// The group was killed, and the direct child is not reaped yet.
    Killed,
}

/// What the next turn waits for.
enum Wait {
    /// A change of a pipe or the program's exit, but no longer than `left`,
    /// when a limit is reached. With `more`, a pipe may already be ready.
    Ready { left: Duration, more: bool },
    /// A look at the group in its grace period.
    Pause(Duration),
    /// The program's exit.
    Exit,
}

enum Turn {
    Wait(Wait),
    Done(mlua::Result<Capture>),
}

struct Run {
    owned: OwnedChild,
    stdin: Option<Pipe<ChildStdin>>,
    stdout: Option<Pipe<ChildStdout>>,
    stderr: Option<Pipe<ChildStderr>>,
    request: Request,
    capture: Capture,
    started: Instant,
    /// When Fino saw that the program had exited. It is reaped only once the
    /// call is complete. Until then its group ID is still its own, and a
    /// failed call can kill the group.
    exited: Option<Instant>,
    stage: Stage,
    /// Why the call failed. `None` when nobody waits for its result.
    failure: Option<Failure>,
    /// What went wrong while the group was stopped.
    cleanup: Vec<String>,
}

impl Run {
    fn start(request: Request, interrupt: &InterruptHandle) -> mlua::Result<Self> {
        let command = command(&request).map_err(Error::external)?;
        let stdin = if request.input.is_empty() {
            Stdio::Null
        } else {
            Stdio::Piped
        };
        let streams = [stdin, stdio(request.stdout), stdio(request.stderr)];
        let mut owned = start(
            &command,
            &request,
            streams,
            Group::Own,
            Operation::Run,
            interrupt,
        )?;
        let started = Instant::now();
        let mut run = Self {
            stdin: owned.child.stdin.take().map(Pipe::new),
            stdout: owned.child.stdout.take().map(Pipe::new),
            stderr: owned.child.stderr.take().map(Pipe::new),
            capture: Capture {
                input_len: request.input.len(),
                stdout_mode: request.stdout,
                stderr_mode: request.stderr,
                ..Capture::default()
            },
            owned,
            request,
            started,
            exited: None,
            stage: Stage::Running,
            failure: None,
            cleanup: Vec::new(),
        };
        if let Err(error) = run.unblock() {
            // Reading them could wait for the program.
            run.stdout = None;
            run.stderr = None;
            run.stop(Some(error.into()));
        }
        Ok(run)
    }

    fn unblock(&self) -> io::Result<()> {
        for fd in [
            self.stdin.as_ref().map(|pipe| pipe.file.as_fd()),
            self.stdout.as_ref().map(|pipe| pipe.file.as_fd()),
            self.stderr.as_ref().map(|pipe| pipe.file.as_fd()),
        ]
        .into_iter()
        .flatten()
        {
            nonblocking(&fd)?;
        }
        Ok(())
    }

    /// Do what can be done now, and move at most `chunks` chunks through each
    /// pipe.
    fn turn(&mut self, chunks: usize, interrupt: &InterruptHandle) -> Turn {
        if self.stage == Stage::Running {
            match self.advance(chunks, interrupt) {
                Ok(Some(wait)) => return Turn::Wait(wait),
                Ok(None) => return Turn::Done(Ok(std::mem::take(&mut self.capture))),
                Err(failure) => self.stop(Some(failure)),
            }
        }
        self.wind_down()
    }

    /// Returns `None` once the program has ended and its output is complete.
    fn advance(
        &mut self,
        chunks: usize,
        interrupt: &InterruptHandle,
    ) -> Result<Option<Wait>, Failure> {
        interrupt.check()?;
        // The limits below count only once the pipes are empty or the chunks
        // are used up. A task can get its turn late, and what a program wrote
        // in time is then still there.
        let mut more = false;
        for _ in 0..chunks {
            more = self.transfer()?;
            if !more {
                break;
            }
        }
        if self.exited.is_none() {
            match self.owned.has_exited() {
                Ok(true) => {
                    self.exited = Some(Instant::now());
                    self.stdin = None;
                }
                Ok(false) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
        let complete = self.exited.is_some() && self.stdout.is_none() && self.stderr.is_none();
        let elapsed = self.started.elapsed();
        let Some(mut left) = poll_interval(complete, self.request.timeout, elapsed)? else {
            status(&mut self.capture, self.owned.wait()?);
            return Ok(None);
        };
        if let Some(exited) = self.exited {
            let open = DRAIN.saturating_sub(exited.elapsed());
            if open.is_zero() {
                return Err(ProcessError::new(
                    "pipe-open-after-exit",
                    "output pipes stayed open after direct-child exit",
                )
                .into());
            }
            left = left.min(open);
        }
        Ok(Some(Wait::Ready { left, more }))
    }

    /// How many more bytes the call may capture.
    fn room(&self) -> usize {
        self.request.limit - self.capture.stdout.len() - self.capture.stderr.len()
    }

    /// Move one chunk through each pipe. Returns whether one could go on.
    fn transfer(&mut self) -> Result<bool, ProcessError> {
        let room = self.room();
        let mut more = read(&mut self.stdout, &mut self.capture.stdout, room)?;
        let room = self.room();
        more |= read(&mut self.stderr, &mut self.capture.stderr, room)?;
        Ok(more | self.write()?)
    }

    fn write(&mut self) -> Result<bool, ProcessError> {
        let Some(pipe) = self.stdin.as_mut() else {
            return Ok(false);
        };
        let rest = &self.request.input[self.capture.written..];
        match pipe.file.write(&rest[..rest.len().min(PIPE_CHUNK)]) {
            Ok(count) => {
                self.capture.written += count;
                if count == 0 || count == rest.len() {
                    self.stdin = None;
                }
                Ok(self.stdin.is_some())
            }
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                self.stdin = None;
                Ok(false)
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(true),
            Err(error) => Err(ProcessError::io("io", error)),
        }
    }

    /// Begin to stop the whole group, unless that has begun. A failed call
    /// stops the background processes too, even when the direct child has
    /// ended. That one is not reaped, so its group ID cannot name others.
    fn stop(&mut self, failure: Option<Failure>) {
        self.failure = failure;
        if self.stage == Stage::Running {
            self.stage = Stage::Stopping;
            self.stdin = None;
            self.owned.ask();
        }
    }

    /// The rest of a call that has failed or was cancelled.
    fn wind_down(&mut self) -> Turn {
        if self.stage == Stage::Stopping {
            if let Some(pause) = self.owned.ending() {
                let (stdout, stderr) = (&mut self.capture.stdout, &mut self.capture.stderr);
                let limit = self.request.limit;
                drain(&mut self.stdout, stdout, stderr.len(), limit);
                drain(&mut self.stderr, stderr, stdout.len(), limit);
                return Turn::Wait(Wait::Pause(pause));
            }
            if let Err(error) = self.owned.end() {
                self.cleanup.push(error.to_string());
                // A program of another user can go on, and would wait for a
                // reader when it writes.
                self.stdout = None;
                self.stderr = None;
            }
            self.stage = Stage::Killed;
        }
        if matches!(self.owned.has_exited(), Ok(false)) {
            return Turn::Wait(Wait::Exit);
        }
        match self.owned.wait() {
            Ok(exit) => status(&mut self.capture, exit),
            Err(error) => self.cleanup.push(format!("reap: {error}")),
        }
        self.keep_rest();
        Turn::Done(self.outcome())
    }

    /// Preserve currently available bytes without waiting for descendant EOF.
    /// The total retained bytes remain bounded even on this failure path.
    fn keep_rest(&mut self) {
        for _ in 0..(self.request.limit / PIPE_CHUNK + 2) {
            let before = self.room();
            let first = read(&mut self.stdout, &mut self.capture.stdout, before);
            let room = self.room();
            let second = read(&mut self.stderr, &mut self.capture.stderr, room);
            for result in [first, second] {
                if let Err(failure) = result
                    && failure.kind != "output-limit"
                {
                    self.cleanup.push(failure.message);
                }
            }
            if self.room() == before {
                break;
            }
        }
    }

    fn outcome(&mut self) -> mlua::Result<Capture> {
        let mut capture = std::mem::take(&mut self.capture);
        let cleanup = self.cleanup.join("; ");
        match self.failure.take() {
            None if cleanup.is_empty() => Ok(capture),
            None => Err(Error::external(ProcessError::new("io", cleanup))),
            Some(Failure::Script(error)) if cleanup.is_empty() => Err(error),
            Some(Failure::Script(error)) => {
                Err(error.context(format!("process cleanup: {cleanup}")))
            }
            Some(Failure::Process(mut failure)) => {
                // A program that could not be stopped is an error in any case.
                if self.request.on_limit == LimitMode::Return
                    && cleanup.is_empty()
                    && let Some(option) = failure.limit()
                {
                    capture.stopped_by = Some(option);
                    return Ok(capture);
                }
                if !cleanup.is_empty() {
                    failure.message.push_str(&format!("; cleanup: {cleanup}"));
                }
                failure.partial = Some(Box::new(capture));
                Err(Error::external(failure))
            }
        }
    }

    /// Go on to the end on this thread.
    fn finish(mut self, interrupt: &InterruptHandle) -> mlua::Result<Capture> {
        loop {
            // One chunk at a time, so that an interruption is seen in between.
            match self.turn(1, interrupt) {
                Turn::Done(result) => return result,
                Turn::Wait(Wait::Ready { left, .. }) => {
                    if let Err(error) = self.poll(left.min(TICK)) {
                        self.stop(Some(error.into()));
                    }
                }
                Turn::Wait(Wait::Pause(pause)) => std::thread::sleep(pause),
                // The next turn reports an error.
                Turn::Wait(Wait::Exit) => drop(self.owned.wait()),
            }
        }
    }

    /// Sleep until a pipe is ready.
    fn poll(&self, wait: Duration) -> io::Result<()> {
        let mut fds = Vec::with_capacity(3);
        if let Some(pipe) = &self.stdout {
            fds.push(PollFd::new(&pipe.file, PollFlags::IN));
        }
        if let Some(pipe) = &self.stderr {
            fds.push(PollFd::new(&pipe.file, PollFlags::IN));
        }
        if let Some(pipe) = &self.stdin {
            fds.push(PollFd::new(&pipe.file, PollFlags::OUT));
        }
        let wait = Timespec::try_from(InterruptHandle::bound_wait(wait))
            .expect("process poll interval fits Timespec");
        match poll(&mut fds, Some(&wait)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

pub(in crate::process) fn execute(
    request: Request,
    interrupt: &InterruptHandle,
) -> mlua::Result<Capture> {
    Run::start(request, interrupt)?.finish(interrupt)
}

/// What wakes the task that waits for a [`Run`].
struct Events {
    signal: Signal,
    alarm: Alarm,
    /// Reports the exit, where the system does.
    _exit: Option<ExitWatch>,
    /// Something is not reported, so the alarm fires every [`TICK`].
    polled: bool,
}

impl Events {
    fn new(signal: Signal, alarm: Alarm, run: &mut Run) -> Self {
        let exit = ExitWatch::new(run.owned.child.id(), &signal);
        let reads = Direction::Read;
        let watched = exit.is_some()
            & (run.stdin.as_mut()).is_none_or(|pipe| pipe.watch(Direction::Write, &signal))
            & (run.stdout.as_mut()).is_none_or(|pipe| pipe.watch(reads, &signal))
            & (run.stderr.as_mut()).is_none_or(|pipe| pipe.watch(reads, &signal));
        Self {
            signal,
            alarm,
            _exit: exit,
            polled: !watched,
        }
    }

    /// Fire the signal when the next turn is due.
    fn expect(&self, wait: &Wait) {
        let (left, more) = match *wait {
            Wait::Ready { left, more } => (left, more),
            Wait::Pause(pause) => (pause, false),
            Wait::Exit => (Duration::MAX, false),
        };
        let left = if self.polled { left.min(TICK) } else { left };
        self.alarm.set(Instant::now().checked_add(left));
        // The turn has seen what was reported before it. The loop runs on
        // this thread, so nothing was reported meanwhile.
        self.signal.clear();
        if more {
            self.signal.notify();
        }
    }
}

/// A [`Run`] that a task waits for and its scope owns.
struct TaskRun {
    run: Run,
    events: Events,
    _registration: Registration,
}

type Slot = Rc<RefCell<Option<TaskRun>>>;

/// Take a turn. Returns `None` while the task has to wait for the signal.
fn turn(
    slot: &Slot,
    interrupt: &InterruptHandle,
    prepare: impl FnOnce(&mut Run),
) -> Option<mlua::Result<Capture>> {
    let mut held = slot.borrow_mut();
    let Some(task) = held.as_mut() else {
        let ended = Operation::Run.invalid("the command has ended");
        return Some(Err(ended));
    };
    prepare(&mut task.run);
    match task.run.turn(DRAIN_CHUNKS, interrupt) {
        Turn::Wait(wait) => {
            task.events.expect(&wait);
            None
        }
        Turn::Done(result) => {
            let ended = held.take();
            drop(held);
            drop(ended);
            Some(result)
        }
    }
}

/// Start a program for a task. `poll` returns its result, or nil when the task
/// should wait for `ready` and call it again. `cancel` stops the program. It
/// returns whether the program is gone, and also has to be repeated until then.
///
/// Returns `None` when this thread has no event loop, and the caller then uses
/// `run`.
pub(in crate::process) fn begin(
    lua: &Lua,
    owner: AnyUserData,
    request: Request,
    interrupt: &InterruptHandle,
) -> mlua::Result<Option<Table>> {
    let signal = Signal::default();
    let Some(alarm) = Alarm::new(&signal) else {
        return Ok(None);
    };
    let slot = Slot::default();
    let (owned, closing) = (slot.clone(), interrupt.clone());
    let registration = owner.borrow::<ResourceOwner>()?.track(move || {
        let Some(TaskRun { mut run, .. }) = owned.take() else {
            return Ok(());
        };
        run.stop(None);
        run.finish(&closing).map(|_| ())
    })?;
    let mut run = Run::start(request, interrupt)?;
    let events = Events::new(signal.clone(), alarm, &mut run);
    slot.replace(Some(TaskRun {
        run,
        events,
        _registration: registration,
    }));

    let table = lua.create_table()?;
    table.raw_set("ready", signal)?;
    let (polled, polling) = (slot.clone(), interrupt.clone());
    table.raw_set(
        "poll",
        lua.create_function(move |lua, ()| {
            turn(&polled, &polling, |_| ())
                .map(|result| result?.table(lua))
                .transpose()
        })?,
    )?;
    let cancelling = interrupt.clone();
    table.raw_set(
        "cancel",
        lua.create_function(move |_, ()| {
            if slot.borrow().is_none() {
                return Ok(true);
            }
            turn(&slot, &cancelling, |run| run.stop(None)).map_or(Ok(false), |result| {
                result?;
                Ok(true)
            })
        })?,
    )?;
    table.set_readonly(true);
    Ok(Some(table))
}
