use fino::{ObjectMember, ObjectType, ReplObject, Runtime, terminal};
use mlua::{Lua, UserData, UserDataFields, UserDataMethods, Value};

struct Counter {
    value: i64,
}

impl UserData for Counter {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("value", |_, this| Ok(this.value));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("increment", |_, this, amount: i64| {
            this.value = this
                .value
                .checked_add(amount)
                .ok_or_else(|| mlua::Error::external("counter overflow"))?;
            Ok(this.value)
        });
        methods.add_method_mut("reset", |_, this, ()| {
            this.value = 0;
            Ok(this.value)
        });
    }
}

impl ReplObject for Counter {
    const TYPE: ObjectType = ObjectType {
        name: "Counter",
        doc: "A mutable counter owned by the Rust host.",
        members: &[
            ObjectMember::field("value", "Current counter value (read only)."),
            ObjectMember::method(
                "increment",
                &["amount"],
                "Add amount and return the new value.",
            ),
            ObjectMember::method("reset", &[], "Reset to zero and return the new value."),
        ],
    };

    fn summary(&self) -> mlua::Result<String> {
        Ok(format!("Counter value={}", self.value))
    }

    fn inspect(&self, lua: &Lua) -> mlua::Result<Value> {
        Ok(Value::Table(
            lua.create_table_from([("value", self.value)])?,
        ))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    runtime
        .lua()
        .globals()
        .set("counter", runtime.create_object(Counter { value: 0 })?)?;
    // Try counter.<Tab>, counter:<Tab>, (h counter), (h counter :increment),
    // (counter:increment 3), (i counter), and (local c counter).
    terminal::run(&runtime, terminal::Options::default())
}
