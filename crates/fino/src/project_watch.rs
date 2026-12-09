use std::{
    ffi::OsStr,
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use fino::{InterruptHandle, mlua};
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use crate::project::Project;

const DEBOUNCE: Duration = Duration::from_millis(75);
const MAX_DEBOUNCE: Duration = Duration::from_millis(300);
const INTERRUPT_POLL: Duration = Duration::from_millis(50);

struct Change {
    first: Instant,
    latest: Instant,
}

#[derive(Default)]
struct Pending {
    change: Option<Change>,
    error: Option<notify::Error>,
}

pub(super) struct Watch {
    _watcher: RecommendedWatcher,
    events: Arc<(Mutex<Pending>, Condvar)>,
}

impl Watch {
    pub fn new(project: &Project) -> mlua::Result<Self> {
        let events = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let callback = events.clone();
        let manifest = project.manifest_path().to_owned();
        let root = project.root().to_owned();
        let config = Config::default()
            .with_follow_symlinks(false)
            .with_event_kinds(
                EventKindMask::CREATE
                    | EventKindMask::REMOVE
                    | EventKindMask::MODIFY_DATA
                    | EventKindMask::MODIFY_NAME,
            );
        let watch_error =
            |error| mlua::Error::runtime(format!("watch {}: {error}", project.root().display()));
        let mut watcher = RecommendedWatcher::new(
            move |result: notify::Result<notify::Event>| {
                let (pending, ready) = &*callback;
                match result {
                    Ok(event) => {
                        if !event.need_rescan()
                            && !event
                                .paths
                                .iter()
                                .any(|path| relevant(path, &root, &manifest))
                        {
                            return;
                        }
                        // Keep one pending run and wait for a quiet period,
                        // up to a fixed limit if edits keep coming.
                        let now = Instant::now();
                        let mut pending = pending.lock().unwrap();
                        let change = pending.change.get_or_insert(Change {
                            first: now,
                            latest: now,
                        });
                        change.latest = now;
                    }
                    Err(error) => {
                        pending.lock().unwrap().error.get_or_insert(error);
                    }
                }
                ready.notify_one();
            },
            config,
        )
        .map_err(watch_error)?;
        watcher
            .watch(project.root(), RecursiveMode::Recursive)
            .map_err(watch_error)?;
        Ok(Self {
            _watcher: watcher,
            events,
        })
    }

    pub fn wait(&self, interrupt: &InterruptHandle) -> mlua::Result<()> {
        let (pending, ready) = &*self.events;
        let mut pending = pending.lock().unwrap();
        loop {
            interrupt.check()?;
            if let Some(error) = pending.error.take() {
                return Err(mlua::Error::runtime(format!("project watch: {error}")));
            }
            let timeout = if let Some(change) = &pending.change {
                let next_run = (change.latest + DEBOUNCE).min(change.first + MAX_DEBOUNCE);
                let delay = next_run.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    pending.change = None;
                    return Ok(());
                }
                INTERRUPT_POLL.min(delay)
            } else {
                INTERRUPT_POLL
            };
            (pending, _) = ready.wait_timeout(pending, timeout).unwrap();
        }
    }
}

fn relevant(path: &Path, root: &Path, manifest: &Path) -> bool {
    path == manifest
        || path.strip_prefix(root).is_ok_and(|relative| {
            !relative.iter().any(|component| component == ".git")
                && matches!(
                    relative.extension().and_then(OsStr::to_str),
                    Some("luau" | "lua" | "fino" | "clj")
                )
        })
}
