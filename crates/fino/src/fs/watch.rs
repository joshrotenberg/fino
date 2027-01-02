use std::{
    fs,
    sync::{Arc, Mutex},
};

use mlua::{AnyUserData, Error, Function, Lua, Value};
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use super::{path_error, path_string};
use crate::{InterruptHandle, event_loop::Signal, task_resources::ResourceOwner};

#[derive(Default)]
struct Pending {
    changed: bool,
    error: Option<String>,
}

pub(super) fn begin(
    lua: &Lua,
    (owner, path, recursive): (AnyUserData, Value, Option<bool>),
) -> mlua::Result<(Function, Signal)> {
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let path = path_string(&path, "fs.watch")?;
    InterruptHandle::check_cleanup_active()?;
    let directory =
        fs::canonicalize(path.as_ref()).map_err(|error| path_error("fs.watch", &path, error))?;
    if !directory
        .metadata()
        .map_err(|error| path_error("fs.watch", &path, error))?
        .is_dir()
    {
        return Err(Error::runtime(format!(
            "fs.watch {:?}: expected a directory",
            path.as_ref()
        )));
    }

    // Coalesce notifications into a single pending invalidation. The callback
    // runs on the watcher thread and never enters the Lua VM.
    let pending = Arc::new(Mutex::new(Pending::default()));
    let events = pending.clone();
    // Wakes the task that waits for the next change.
    let noticed = Signal::default();
    let notice = noticed.clone();
    let slot = Arc::new(Mutex::new(None::<RecommendedWatcher>));
    let cleanup = slot.clone();
    owner.register(move || {
        let watcher = cleanup.lock().unwrap().take();
        drop(watcher);
        Ok(())
    })?;

    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(
            EventKindMask::CREATE
                | EventKindMask::REMOVE
                | EventKindMask::MODIFY_DATA
                | EventKindMask::MODIFY_NAME,
        );
    let watcher_error = |error| Error::runtime(format!("fs.watch {:?}: {error}", path.as_ref()));
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<notify::Event>| {
            let mut pending = events.lock().unwrap();
            match result {
                Ok(_) => pending.changed = true,
                Err(error) => {
                    pending.error.get_or_insert_with(|| error.to_string());
                }
            }
            drop(pending);
            notice.notify_all();
        },
        config,
    )
    .map_err(watcher_error)?;
    let mode = if recursive.unwrap_or(false) {
        RecursiveMode::Recursive
    } else {
        RecursiveMode::NonRecursive
    };
    watcher.watch(&directory, mode).map_err(watcher_error)?;
    let active = slot.clone();
    let poll = lua.create_function(move |_, ()| {
        if active.lock().unwrap().is_none() {
            return Err(Error::runtime("filesystem watch scope has closed"));
        }
        // Before the notification is taken, so a refused poll keeps it.
        InterruptHandle::check_cleanup_active()?;
        let mut pending = pending.lock().unwrap();
        if let Some(error) = &pending.error {
            return Err(Error::runtime(format!("fs.watch: {error}")));
        }
        Ok(std::mem::take(&mut pending.changed))
    })?;
    *slot.lock().unwrap() = Some(watcher);
    Ok((poll, noticed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InlineLanguage, load_inline, standard_context};

    #[test]
    fn scope_closes_the_native_watch_even_if_lua_keeps_the_poll_function() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let lua = Lua::new();
        let ctx = standard_context(&lua, InterruptHandle::default())?;
        ctx.raw_set("fs", crate::disk_filesystem(&lua)?)?;
        let script = load_inline(
            &lua,
            InlineLanguage::Luau,
            r#"
local task = require("@fino/task")
local ctx, path = ...
local poll
assert(task.scope(ctx, function(scope)
    poll = ctx.fs.watch(scope.resource_owner(), path)
end) == "completed")
return poll
"#,
        )?;
        for _ in 0..2 {
            let poll: Function = script.call((&ctx, temp.path().to_str().unwrap()))?;
            let error = poll.call::<bool>(()).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("filesystem watch scope has closed"),
                "{error}"
            );
        }
        Ok(())
    }
}
