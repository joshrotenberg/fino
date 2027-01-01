//! The event loop of a build without the `host` feature: there is none. The
//! task clock then takes the way it has for a thread that the system refused a
//! poller, and sleeps in short steps.
use std::{io, rc::Rc, sync::Arc, time::Duration};

pub(crate) use crate::signal::{Signal, WakeQueue};

pub(crate) enum Shared {}

impl Shared {
    pub(crate) fn wake(&self) {
        match *self {}
    }
}

pub(crate) enum EventLoop {}

impl EventLoop {
    pub(crate) fn current() -> io::Result<Rc<Self>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn shared(&self) -> Arc<Shared> {
        match *self {}
    }

    pub(crate) fn turn(&self, _timeout: Duration, _pending: impl Fn() -> bool) {
        match *self {}
    }
}

pub(crate) struct InterruptWatch;

impl InterruptWatch {
    pub(crate) fn new(_interrupt: &crate::InterruptHandle) -> Option<Self> {
        None
    }
}

pub(crate) struct SleepWaker;

impl SleepWaker {
    pub(crate) fn current() -> Option<Self> {
        None
    }

    pub(crate) fn wake(&self) {}
}
