//! Rust-owned cleanup around a Luau task scope.

use std::sync::{Arc, Mutex};

use mlua::{Error, ErrorContext, Function, Lua, UserData, Value};

type Cleanup = Box<dyn FnOnce() -> mlua::Result<()> + Send>;

#[derive(Clone)]
pub(crate) struct ResourceOwner(Arc<Mutex<Option<Vec<Cleanup>>>>);

impl UserData for ResourceOwner {}

impl ResourceOwner {
    #[cfg(unix)]
    pub(crate) fn register(
        &self,
        cleanup: impl FnOnce() -> mlua::Result<()> + Send + 'static,
    ) -> mlua::Result<()> {
        self.0
            .lock()
            .unwrap()
            .as_mut()
            .ok_or_else(|| Error::runtime("task resource scope is closed"))?
            .push(Box::new(cleanup));
        Ok(())
    }

    fn close(&self) -> mlua::Result<()> {
        let cleanups = self.0.lock().unwrap().take().unwrap_or_default();
        let mut first_error = None;
        for cleanup in cleanups.into_iter().rev() {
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
    let owner = CloseOnDrop(ResourceOwner(Arc::new(Mutex::new(Some(Vec::new())))));
    let token = lua.create_userdata(owner.0.clone())?;
    let result = run.call::<Value>(token);
    match (result, owner.0.close()) {
        (Err(error), Err(cleanup)) => Err(error.context(format!("task scope cleanup: {cleanup}"))),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Ok(result), Ok(())) => Ok(result),
    }
}
