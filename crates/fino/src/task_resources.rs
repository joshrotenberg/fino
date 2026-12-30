//! Rust-owned cleanup around a Luau task scope.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::Arc,
};

use mlua::{Error, ErrorContext, Function, Lua, UserData, UserDataMethods, Value};

use crate::{
    errors::message,
    event_loop::{Signal, WakeQueue},
};

// Cleanups run on the VM thread, so they can hold that thread's loop sources.
type Cleanup = Box<dyn FnOnce() -> mlua::Result<()>>;

#[derive(Default)]
struct Resources {
    next: u64,
    cleanups: BTreeMap<u64, Cleanup>,
}

#[derive(Clone)]
pub(crate) struct ResourceOwner(Rc<RefCell<Option<Resources>>>, Arc<WakeQueue>);

pub(crate) struct Registration {
    owner: Weak<RefCell<Option<Resources>>>,
    id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            let removed = owner
                .borrow_mut()
                .as_mut()
                .and_then(|resources| resources.cleanups.remove(&self.id));
            drop(removed);
        }
    }
}

impl UserData for ResourceOwner {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // `@fino/task-channel` wakes its own waiting tasks.
        methods.add_method("signal", |_, _, ()| Ok(Signal::default()));
    }
}

impl ResourceOwner {
    fn new() -> mlua::Result<Self> {
        let queue = WakeQueue::new();
        Ok(Self(
            Rc::new(RefCell::new(Some(Resources::default()))),
            queue,
        ))
    }

    /// The scope's fired host events, in the order they fired.
    pub(crate) fn wake_queue(&self) -> &Arc<WakeQueue> {
        &self.1
    }

    pub(crate) fn register(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + 'static,
    ) -> mlua::Result<()> {
        self.add(cleanup).map(|_| ())
    }

    pub(crate) fn track(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + 'static,
    ) -> mlua::Result<Registration> {
        let id = self.add(cleanup)?;
        Ok(Registration {
            owner: Rc::downgrade(&self.0),
            id,
        })
    }

    fn add(&self, cleanup: impl FnOnce() -> mlua::Result<()> + 'static) -> mlua::Result<u64> {
        let mut state = self.0.borrow_mut();
        let resources = state
            .as_mut()
            .ok_or_else(|| Error::runtime("task resource scope is closed"))?;
        let id = resources.next;
        resources.next = id
            .checked_add(1)
            .ok_or_else(|| Error::runtime("too many task resources"))?;
        resources.cleanups.insert(id, Box::new(cleanup));
        Ok(id)
    }

    fn close(&self) -> mlua::Result<()> {
        let resources = self.0.borrow_mut().take().unwrap_or_default();
        let mut first_error = None;
        for cleanup in resources.cleanups.into_values().rev() {
            if let Err(error) = cleanup() {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

struct CloseOnDrop(ResourceOwner);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}

pub(crate) fn with_resources(lua: &Lua, run: Function) -> mlua::Result<Value> {
    let owner = CloseOnDrop(ResourceOwner::new()?);
    let token = lua.create_userdata(owner.0.clone())?;
    let result = run.call::<Value>(token);
    match (result, owner.0.close()) {
        (Err(error), Err(cleanup)) => Err(error.context(format!(
            "task scope cleanup failed ({}) after this error",
            message(&cleanup)
        ))),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Ok(result), Ok(())) => Ok(result),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn released_registrations_leave_only_live_resources_in_cleanup_order() -> mlua::Result<()> {
        let owner = ResourceOwner::new()?;
        let observed = Arc::new(Mutex::new(Vec::new()));
        let first = observed.clone();
        owner.register(move || {
            first.lock().unwrap().push(1);
            Ok(())
        })?;
        for _ in 0..256 {
            drop(owner.track(|| panic!("released resource was cleaned again"))?);
        }
        let last = observed.clone();
        let _registration = owner.track(move || {
            last.lock().unwrap().push(2);
            Ok(())
        })?;
        assert_eq!(owner.0.borrow().as_ref().unwrap().cleanups.len(), 2);
        owner.close()?;
        assert_eq!(&*observed.lock().unwrap(), &[2, 1]);
        Ok(())
    }
}
