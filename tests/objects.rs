use std::cell::Cell;
use std::rc::Rc;

use fino::{Event, ObjectMember, ObjectType, ReplObject, Runtime, Session, Submission};
use mlua::{Lua, UserData, UserDataFields, UserDataMethods, Value};

struct Counter {
    value: i64,
    getter_calls: Rc<Cell<usize>>,
    inspections: Rc<Cell<usize>>,
}

impl UserData for Counter {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("value", |_, this| {
            this.getter_calls.set(this.getter_calls.get() + 1);
            Ok(this.value)
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("add-count", |_, this, amount: i64| {
            this.value += amount;
            Ok(this.value)
        });
        methods.add_method("hidden", |_, _, ()| Ok("not advertised"));
    }
}

impl ReplObject for Counter {
    const TYPE: ObjectType = ObjectType {
        name: "Counter",
        doc: "Count things in Rust.",
        members: &[
            ObjectMember::field("value", "The current count (read only)."),
            ObjectMember::method("add-count", &["amount"], "Increase the count by amount."),
        ],
    };
    fn summary(&self) -> mlua::Result<String> {
        Ok(format!("Counter value={}", self.value))
    }
    fn inspect(&self, lua: &Lua) -> mlua::Result<Value> {
        self.inspections.set(self.inspections.get() + 1);
        Ok(Value::Table(
            lua.create_table_from([("count", self.value)])?,
        ))
    }
}

fn submit(session: &Session, source: &str) -> Vec<Event> {
    let source = format!("{source}\n");
    let mut event = session.advance(Submission::Source(&source)).unwrap();
    let mut events = Vec::new();
    loop {
        match event {
            Event::Read { depth: 0 } => return events,
            Event::Read { .. } | Event::Finished => panic!("unexpected {event:?}"),
            _ => events.push(event),
        }
        event = session.advance(Submission::Continue).unwrap();
    }
}

fn values(session: &Session, source: &str) -> String {
    submit(session, source)
        .into_iter()
        .map(|event| match event {
            Event::Values(values) => values.join("\t"),
            event => panic!("unexpected {event:?}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn source_and_doc_search_use_static_object_metadata_while_exclusively_borrowed() {
    let runtime = Runtime::new().unwrap();
    let getter_calls = Rc::new(Cell::new(0));
    let inspections = Rc::new(Cell::new(0));
    let object = runtime
        .create_object(Counter {
            value: 42,
            getter_calls: getter_calls.clone(),
            inspections: inspections.clone(),
        })
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("counter", object.clone())
        .unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(&session, "(local café counter)");
    let borrowed = object.borrow_mut::<Counter>().unwrap();
    let source = values(&session, "(s café :add-count)");
    assert!(source.contains("(Counter:add-count amount)"), "{source}");
    assert!(source.contains("Rust member; no language source"));
    assert_eq!(values(&session, ",find café:add-count"), source);
    assert!(values(&session, ",find counter.value").contains("Counter.value [field]"));
    let search = values(&session, "(repl.search :count)");
    for expected in [
        "Counter [Rust type]",
        "Counter:add-count [Rust method]",
        "Counter.value [Rust field]",
        "café:add-count [Rust method]",
    ] {
        assert!(search.contains(expected), "missing {expected}: {search}");
    }
    assert!(
        matches!(submit(&session, ",find counter.hidden").as_slice(), [Event::Error{kind,..}] if kind == "Repl")
    );
    assert_eq!(getter_calls.get(), 0);
    assert_eq!(inspections.get(), 0);
    assert_eq!(borrowed.value, 42);
}

#[test]
fn paging_reuses_object_metadata_summaries_and_explicit_snapshots() {
    let runtime = Runtime::new().unwrap();
    let getter_calls = Rc::new(Cell::new(0));
    let inspections = Rc::new(Cell::new(0));
    let object = runtime
        .create_object(Counter {
            value: 4,
            getter_calls: getter_calls.clone(),
            inspections: inspections.clone(),
        })
        .unwrap();
    runtime.lua().globals().set("counter", object).unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(&session, "counter");
    values(&session, "(counter:add-count 38)");
    assert_eq!(
        submit(&session, "(page (v 1))"),
        [
            Event::Page("#<Counter value=42>".into()),
            Event::Values(vec![])
        ]
    );
    let help = submit(&session, "(page (h counter :add-count))");
    assert!(matches!(&help[0], Event::Page(text) if text.contains("(Counter:add-count amount)")));
    assert_eq!(getter_calls.get(), 0);
    assert_eq!(inspections.get(), 0);
    let inspection = submit(&session, "(page (i counter))");
    assert!(matches!(&inspection[0], Event::Page(text) if text == "Counter\n{:count 42}"));
    assert_eq!(getter_calls.get(), 0);
    assert_eq!(inspections.get(), 1);
    assert_eq!(session.next_result().unwrap(), 3);
    assert_eq!(values(&session, "(= counter (v 1))"), "true");
}

#[test]
fn objects_are_discoverable_through_aliases_without_executing_getters() {
    let runtime = Runtime::new().unwrap();
    let getter_calls = Rc::new(Cell::new(0));
    let inspections = Rc::new(Cell::new(0));
    let object = runtime
        .create_object(Counter {
            value: 4,
            getter_calls: getter_calls.clone(),
            inspections: inspections.clone(),
        })
        .unwrap();
    runtime
        .lua()
        .globals()
        .set("counter", object.clone())
        .unwrap();
    // Existing instances and subsequent instances use the same type description.
    runtime.register_object_type::<Counter>().unwrap();
    let second = runtime
        .lua()
        .create_userdata(Counter {
            value: 90,
            getter_calls: getter_calls.clone(),
            inspections: inspections.clone(),
        })
        .unwrap();
    runtime.lua().globals().set("second", second).unwrap();
    let session = runtime.session().unwrap();
    assert_eq!(
        session.advance(Submission::Continue).unwrap(),
        Event::Read { depth: 0 }
    );
    values(&session, "(local café counter) (local box {:job counter})");

    // Discovery even works while the host holds an exclusive borrow.
    let mut borrowed = object.borrow_mut::<Counter>().unwrap();
    for path in ["counter", "café", "box.job", "second", "_G.counter"] {
        assert_eq!(
            session.complete(&format!("{path}."), "").unwrap(),
            [format!("{path}.add-count"), format!("{path}.value")]
        );
        assert_eq!(
            session.complete(&format!("{path}:"), "").unwrap(),
            [format!("{path}:add-count")]
        );
    }
    assert_eq!(
        session.complete("café:v", "").unwrap(),
        Vec::<String>::new()
    );
    let help = values(&session, "(h café)");
    assert!(help.contains("Count things in Rust."), "{help}");
    assert!(help.contains("(Counter:add-count amount)"), "{help}");
    assert!(help.contains("Counter.value [field]"), "{help}");
    assert_eq!(
        values(&session, "(h counter :add-count)"),
        "(Counter:add-count amount)\nIncrease the count by amount."
    );
    assert!(values(&session, "(h counter :value)").contains("read only"));
    assert_eq!(getter_calls.get(), 0);
    assert_eq!(inspections.get(), 0);
    assert_eq!(values(&session, "counter"), "#<Counter unavailable>");
    assert!(matches!(
        &submit(&session, "(i counter)")[0],
        Event::Error { .. }
    ));
    borrowed.value = 10;
    drop(borrowed);

    assert_eq!(values(&session, "counter"), "#<Counter value=10>");
    assert_eq!(values(&session, "(i café)"), "Counter\n{:count 10}");
    assert_eq!(inspections.get(), 1);
    assert_eq!(values(&session, "(café:add-count 7)"), "17");
    assert_eq!(values(&session, "(i counter)"), "Counter\n{:count 17}");
    assert_eq!(values(&session, "(i second)"), "Counter\n{:count 90}");
    assert_eq!(
        values(&session, "{:object counter}"),
        "{:object #<Counter value=17>}"
    );
    assert_eq!(values(&session, "counter.value"), "17");
    assert_eq!(getter_calls.get(), 1);
    assert!(matches!(
        &submit(&session, "(h counter :missing)")[0],
        Event::Error { .. }
    ));
    assert_eq!(values(&session, "(+ 1 2)"), "3");
}

#[test]
fn userdata_without_a_description_keeps_ordinary_mlua_behavior() {
    struct Opaque;
    impl UserData for Opaque {}
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("opaque", runtime.lua().create_userdata(Opaque).unwrap())
        .unwrap();
    let session = runtime.session().unwrap();
    assert_eq!(
        session.advance(Submission::Continue).unwrap(),
        Event::Read { depth: 0 }
    );
    assert!(session.complete("opaque.", "opaque.").unwrap().is_empty());
    assert!(values(&session, "(h opaque)").starts_with("Type: userdata\n"));
    assert!(values(&session, "(i opaque)").starts_with("Type: userdata\n"));
}

#[test]
fn object_metadata_is_available_to_both_script_languages() {
    let runtime = Runtime::new().unwrap();
    let object = runtime
        .create_object(Counter {
            value: 1,
            getter_calls: Rc::default(),
            inspections: Rc::default(),
        })
        .unwrap();
    runtime.lua().globals().set("counter", object).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let lua = dir.path().join("object.lua");
    let fennel = dir.path().join("object.fnl");
    std::fs::write(
        &lua,
        "counter['add-count'](counter, 4); return require('repl').help(counter, 'value').text",
    )
    .unwrap();
    std::fs::write(
        &fennel,
        "(counter:add-count 6) (. (repl.inspect counter) :text)",
    )
    .unwrap();
    let help = runtime.run_file(&lua, &[]).unwrap();
    assert!(
        help.front()
            .unwrap()
            .as_string()
            .unwrap()
            .to_str()
            .unwrap()
            .contains("read only")
    );
    let inspection = runtime.run_file(&fennel, &[]).unwrap();
    assert_eq!(
        inspection
            .front()
            .unwrap()
            .as_string()
            .unwrap()
            .to_str()
            .unwrap(),
        "Counter\n{:count 11}"
    );
}

#[test]
fn invalid_descriptions_do_not_reserve_a_type_name() {
    struct Invalid;
    struct Valid;
    struct Collision;
    impl UserData for Invalid {}
    impl UserData for Valid {}
    impl UserData for Collision {}
    impl ReplObject for Invalid {
        const TYPE: ObjectType = ObjectType {
            name: "Unique",
            doc: "Invalid duplicate members.",
            members: &[
                ObjectMember::field("same", "first"),
                ObjectMember::field("same", "second"),
            ],
        };
        fn inspect(&self, _: &Lua) -> mlua::Result<Value> {
            Ok(Value::Nil)
        }
    }
    impl ReplObject for Valid {
        const TYPE: ObjectType = ObjectType {
            name: "Unique",
            doc: "Valid.",
            members: &[],
        };
        fn inspect(&self, _: &Lua) -> mlua::Result<Value> {
            Ok(Value::Integer(42))
        }
    }
    impl ReplObject for Collision {
        const TYPE: ObjectType = ObjectType {
            name: "Unique",
            doc: "A different Rust type.",
            members: &[],
        };
        fn inspect(&self, _: &Lua) -> mlua::Result<Value> {
            Ok(Value::Nil)
        }
    }
    let runtime = Runtime::new().unwrap();
    assert!(runtime.register_object_type::<Invalid>().is_err());
    runtime.register_object_type::<Valid>().unwrap();
    runtime.register_object_type::<Valid>().unwrap();
    assert!(runtime.register_object_type::<Collision>().is_err());
    let object = runtime.create_object(Valid).unwrap();
    runtime
        .lua()
        .globals()
        .set("valid", object.clone())
        .unwrap();
    let session = runtime.session().unwrap();
    assert_eq!(
        session.advance(Submission::Continue).unwrap(),
        Event::Read { depth: 0 }
    );
    assert_eq!(values(&session, "(i valid)"), "Unique\n42");
    // Consumed userdata lose their type identity; printing raises an ordinary
    // mlua error, which must not damage the interactive session.
    object.take::<Valid>().unwrap();
    assert!(session.complete("valid.", "valid.").unwrap().is_empty());
    assert!(matches!(&submit(&session, "valid")[0], Event::Error { .. }));
    assert_eq!(values(&session, "(+ 20 22)"), "42");
}
