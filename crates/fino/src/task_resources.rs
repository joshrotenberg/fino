//! Rust-owned cleanup around a Luau task scope.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};

use mlua::{Error, ErrorContext, Function, Lua, UserData, Value};

use crate::errors::message;

type Cleanup = Box<dyn FnOnce() -> mlua::Result<()> + Send>;

#[derive(Default)]
struct Resources {
    next: u64,
    cleanups: BTreeMap<u64, Cleanup>,
}

#[derive(Clone)]
pub(crate) struct ResourceOwner(Arc<Mutex<Option<Resources>>>);

pub(crate) struct Registration {
    owner: Weak<Mutex<Option<Resources>>>,
    id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            let removed = owner
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|resources| resources.cleanups.remove(&self.id));
            drop(removed);
        }
    }
}

impl UserData for ResourceOwner {}

impl ResourceOwner {
    pub(crate) fn register(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + Send + 'static,
    ) -> mlua::Result<()> {
        self.add(cleanup).map(|_| ())
    }

    pub(crate) fn track(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + Send + 'static,
    ) -> mlua::Result<Registration> {
        let id = self.add(cleanup)?;
        Ok(Registration {
            owner: Arc::downgrade(&self.0),
            id,
        })
    }

    fn add(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + Send + 'static,
    ) -> mlua::Result<u64> {
        let mut state = self.0.lock().unwrap();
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
        let resources = self.0.lock().unwrap().take().unwrap_or_default();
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
    let owner = CloseOnDrop(ResourceOwner(Arc::new(Mutex::new(Some(
        Resources::default(),
    )))));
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
    use super::*;

    #[test]
    fn released_registrations_leave_only_live_resources_in_cleanup_order() -> mlua::Result<()> {
        let owner = ResourceOwner(Arc::new(Mutex::new(Some(Resources::default()))));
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
        assert_eq!(owner.0.lock().unwrap().as_ref().unwrap().cleanups.len(), 2);
        owner.close()?;
        assert_eq!(&*observed.lock().unwrap(), &[2, 1]);
        Ok(())
    }
}
