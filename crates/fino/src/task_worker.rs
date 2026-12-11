use std::{
    future::Future,
    io,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
};

use tokio::sync::oneshot;

use crate::task_resources::ResourceOwner;

#[derive(Clone)]
pub(crate) struct WorkerSlot {
    worker: Arc<Mutex<Option<Worker>>>,
    name: &'static str,
    error: fn(io::Error) -> mlua::Error,
}

struct Worker {
    cancel: oneshot::Sender<()>,
    thread: JoinHandle<()>,
}

impl WorkerSlot {
    pub(crate) fn new(name: &'static str, error: fn(io::Error) -> mlua::Error) -> Self {
        Self {
            worker: Arc::default(),
            name,
            error,
        }
    }

    pub(crate) fn owned(
        owner: &ResourceOwner,
        name: &'static str,
        error: fn(io::Error) -> mlua::Error,
    ) -> mlua::Result<Self> {
        let slot = Self::new(name, error);
        let cleanup = slot.clone();
        owner.register(move || cleanup.close())?;
        Ok(slot)
    }

    pub(crate) fn start(
        &self,
        guard: impl Send + 'static,
        future: impl Future<Output = ()> + Send + 'static,
    ) -> mlua::Result<()> {
        let (cancel, stop) = oneshot::channel();
        let (started, startup) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name(self.name.into())
            .spawn(move || {
                let _guard = guard;
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                if started.send(Ok(())).is_err() {
                    return;
                }
                runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = stop => {}
                        _ = future => {}
                    }
                });
            })
            .map_err(self.error)?;
        let result = startup
            .recv()
            .map_err(io::Error::other)
            .and_then(|result| result)
            .map_err(self.error);
        if let Err(error) = result {
            let _ = thread.join();
            return Err(error);
        }
        *self.worker.lock().unwrap() = Some(Worker { cancel, thread });
        Ok(())
    }

    pub(crate) fn close(&self) -> mlua::Result<()> {
        let worker = self.worker.lock().unwrap().take();
        if let Some(worker) = worker {
            let _ = worker.cancel.send(());
            worker.thread.join().map_err(|_| {
                (self.error)(io::Error::other(format!("{} worker panicked", self.name)))
            })?;
        }
        Ok(())
    }
}
