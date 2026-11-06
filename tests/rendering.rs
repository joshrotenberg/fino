use std::cell::Cell;
use std::rc::Rc;

use fino::{Event, ObjectMember, ObjectType, ReplObject, Runtime, Session, Submission};
use mlua::{Lua, Table, UserData, Value};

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
            other => panic!("{source}: unexpected {other:?}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn depth_and_unicode_length_limits_preserve_live_results_arity_and_history() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load("saved = {a={b={c=42}}}; wide = {}; for n=1,10000 do wide[n]=n end")
        .exec()
        .unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    assert_eq!(values(&session, "saved"), "{:a {:b {:c 42}}}");
    let next = session.next_result().unwrap();
    assert_eq!(
        submit(&session, "(repl.configure_render {:depth 2 :length 40})"),
        [Event::Values(vec![])]
    );
    assert_eq!(session.next_result().unwrap(), next);
    assert_eq!(values(&session, "(v 1)"), "{:a {...}}");
    assert_eq!(
        values(&session, "(repl.render (v 1) {:depth 8 :length false})"),
        "{:a {:b {:c 42}}}"
    );
    assert_eq!(values(&session, "(= saved (v 1))"), "true");
    values(&session, "(set saved.a.b.c 99)");
    assert_eq!(
        values(&session, "(repl.render (v 1) {:depth 8 :length false})"),
        "{:a {:b {:c 99}}}"
    );
    let wide = values(&session, "wide");
    assert_eq!(wide.split("\n... <").next().unwrap().chars().count(), 40);
    assert!(wide.contains("rendering truncated: length 40"), "{wide}");
    assert_eq!(values(&session, "(# (v))"), "10000");
    values(&session, "(repl.configure_render {:length 4})");
    let unicode = values(&session, "\"é🙂漢xyz\"");
    assert!(unicode.starts_with("\"é🙂漢\n"), "{unicode}");
    assert!(!unicode.contains('\u{fffd}'));
    assert_eq!(
        values(&session, "(repl.render \"é🙂漢xyz\" {:length false})"),
        "\"é🙂漢xyz\""
    );
    assert_eq!(
        submit(&session, "(values nil false 42)"),
        [Event::Values(vec![
            "nil".into(),
            "fals\n... <rendering truncated: length 4; use repl.render/page with {:length false}>"
                .into(),
            "42".into()
        ])]
    );
    assert_eq!(values(&session, "(= nil (v))"), "true");
    values(&session, "(repl.configure_render {:length false})");
    let expiring = session.next_result().unwrap();
    values(&session, "false");
    for _ in 0..100 {
        values(&session, "nil");
    }
    assert!(
        matches!(submit(&session, &format!("(v {expiring})")).as_slice(), [Event::Error { message, .. }] if message.contains("no retained result"))
    );
}

#[test]
fn documents_inspection_and_paging_share_defaults_and_explicit_expansion() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(
        &session,
        "(fn tool [] \"A documented helper with enough words to exceed a short length cap.\" 42)",
    );
    values(&session, "(local data {:a {:b {:c 42}}})");
    values(&session, "(repl.configure_render {:depth 2 :length 30})");
    let help = values(&session, "(h tool)");
    assert!(help.contains("rendering truncated: length 30"), "{help}");
    let next = session.next_result().unwrap();
    assert_eq!(
        submit(&session, "(page (h tool))"),
        [Event::Page(help), Event::Values(vec![])]
    );
    assert_eq!(session.next_result().unwrap(), next);
    let expanded = values(&session, "(repl.render (h tool) {:length false})");
    assert!(
        expanded.contains("exceed a short length cap."),
        "{expanded}"
    );
    assert!(!expanded.contains("truncated"));
    assert_eq!(
        submit(&session, "(page (h tool) {:length false})"),
        [Event::Page(expanded), Event::Values(vec![])]
    );
    let detail = values(&session, "(i data {:depth 8 :length false})");
    assert!(detail.contains("{:a {:b {:c 42}}}"), "{detail}");
    assert_eq!(
        submit(&session, "(page (i data {:depth 8 :length false}))"),
        [Event::Page(detail), Event::Values(vec![])]
    );
    assert_eq!(
        submit(&session, "(page data {:depth 8 :length false})"),
        [
            Event::Page("{:a {:b {:c 42}}}".into()),
            Event::Values(vec![])
        ]
    );
    // A formatted document keeps its chosen depth and can be expanded in length.
    let help_data = values(&session, "(repl.render (h data) {:length false})");
    assert!(help_data.contains("{:a {...}}"), "{help_data}");
    values(&session, "(repl.configure_render {:depth 1 :length false})");
    assert!(values(&session, "(h)").starts_with("Fino\n"));
}

#[test]
fn settings_are_atomic_copied_vm_local_and_errors_recover() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    values(
        &session,
        "(local options (repl.render_options)) (set options.depth 1)",
    );
    assert_eq!(values(&session, "(. (repl.render_options) :depth)"), "4");
    for opts in [
        "{:depth 2 :length 0}",
        "{:depth 0}",
        "{:depth 129}",
        "{:depth false}",
        "{:length -1}",
        "{:length 1.5}",
        "{:length math.huge}",
        "{:wat 3}",
        "42",
    ] {
        let events = submit(&session, &format!("(repl.configure_render {opts})"));
        assert!(
            matches!(events.as_slice(), [Event::Error { .. }]),
            "{opts}: {events:?}"
        );
        assert_eq!(values(&session, "(. (repl.render_options) :depth)"), "4");
        assert_eq!(
            values(&session, "(. (repl.render_options) :length)"),
            "8000"
        );
    }
    for call in [
        "(i {} {:depth 0})",
        "(page {} {:length 0})",
        "(repl.render {} {:unknown 1})",
    ] {
        assert!(matches!(
            submit(&session, call).as_slice(),
            [Event::Error { .. }]
        ));
    }
    values(&session, "(repl.configure_render {:depth 8 :length false})");
    values(&session, "(repl.configure_render {:depth 2})");
    assert_eq!(
        values(&session, "(. (repl.render_options) :length)"),
        "false"
    );
    assert!(
        session
            .complete("repl.ren", "")
            .unwrap()
            .contains(&"repl.render".into())
    );
    assert!(values(&session, "(h repl.render)").contains("formatter traversal cost"));
    assert_eq!(session.advance(Submission::Eof).unwrap(), Event::Finished);
    let second = runtime.session().unwrap();
    second.advance(Submission::Continue).unwrap();
    assert_eq!(values(&second, "(. (repl.render_options) :depth)"), "2");
    let other = Runtime::new().unwrap();
    let defaults: Table = other
        .lua()
        .load("return repl.render_options()")
        .eval()
        .unwrap();
    assert_eq!(defaults.get::<i64>("depth").unwrap(), 4);
}

#[test]
fn cycles_custom_views_and_byte_strings_keep_fennel_formatting() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
      cycle = {label='é🙂'}; cycle.self = cycle
      custom = setmetatable({}, {__fennelview=function() return 'CUSTOM VIEW' end})
      bytes = '\255\195\169'
    "#,
        )
        .exec()
        .unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    let cyclic = values(&session, "cycle");
    assert!(
        cyclic.contains("@1{...") && cyclic.contains("é🙂"),
        "{cyclic}"
    );
    assert_eq!(values(&session, "custom"), "CUSTOM VIEW");
    let byte_string = values(&session, "bytes");
    assert!(
        byte_string.contains("255") && byte_string.contains('é'),
        "{byte_string}"
    );
    values(&session, "(repl.configure_render {:length 6})");
    assert!(values(&session, "custom").starts_with("CUSTOM\n... <rendering truncated"));
    assert_eq!(values(&session, "(= cycle.self cycle)"), "true");
}

struct Node {
    snapshot: Table,
    inspections: Rc<Cell<usize>>,
    summaries: Rc<Cell<usize>>,
}
impl UserData for Node {}
impl ReplObject for Node {
    const TYPE: ObjectType = ObjectType {
        name: "Node",
        doc: "Nested Rust handle.",
        members: &[ObjectMember::field("label", "A static description.")],
    };
    fn summary(&self) -> mlua::Result<String> {
        self.summaries.set(self.summaries.get() + 1);
        Ok("Node café🙂".into())
    }
    fn inspect(&self, _: &Lua) -> mlua::Result<Value> {
        self.inspections.set(self.inspections.get() + 1);
        Ok(Value::Table(self.snapshot.clone()))
    }
}

#[test]
fn nested_rust_values_use_summaries_and_only_explicit_inspection_takes_snapshots() {
    let runtime = Runtime::new().unwrap();
    let inspections = Rc::new(Cell::new(0));
    let summaries = Rc::new(Cell::new(0));
    let inner = runtime
        .create_object(Node {
            snapshot: runtime.lua().create_table().unwrap(),
            inspections: inspections.clone(),
            summaries: summaries.clone(),
        })
        .unwrap();
    let children = runtime.lua().create_table_from([("inner", inner)]).unwrap();
    let snapshot = runtime
        .lua()
        .create_table_from([("children", children)])
        .unwrap();
    let outer = runtime
        .create_object(Node {
            snapshot,
            inspections: inspections.clone(),
            summaries: summaries.clone(),
        })
        .unwrap();
    runtime.lua().globals().set("node", outer).unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    assert_eq!(session.complete("node.", "").unwrap(), ["node.label"]);
    assert_eq!(summaries.get(), 0);
    assert_eq!(inspections.get(), 0);
    assert!(values(&session, "{:node node}").contains("#<Node café🙂>"));
    assert_eq!(inspections.get(), 0);
    let detail = values(&session, "(i node {:depth 8 :length false})");
    assert!(
        detail.contains("{:children {:inner #<Node café🙂>}}"),
        "{detail}"
    );
    assert_eq!(inspections.get(), 1);
    values(&session, "(repl.configure_render {:length 10})");
    let help = values(&session, "(h node)");
    assert!(help.contains("truncated"));
    assert_eq!(inspections.get(), 1);
}
