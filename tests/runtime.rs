use fino::{Event, Runtime, Session, Submission};

fn ready(session: &Session) {
    assert_eq!(
        session.advance(Submission::Continue).unwrap(),
        Event::Read { depth: 0 }
    );
}

fn submit(session: &Session, source: &str) -> Vec<Event> {
    let source = format!("{source}\n");
    let mut event = session.advance(Submission::Source(&source)).unwrap();
    let mut events = Vec::new();
    loop {
        match event {
            Event::Read { depth: 0 } | Event::Finished => return events,
            Event::Read { depth } => panic!("unexpected continuation: {depth}"),
            _ => events.push(event),
        }
        event = session.advance(Submission::Continue).unwrap();
    }
}

fn values(events: &[Event]) -> String {
    events
        .iter()
        .map(|e| match e {
            Event::Values(v) => v.join("\t"),
            Event::Error { kind, message, .. } => panic!("{kind}: {message}"),
            _ => panic!("unexpected {e:?}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn host_bindings_work_in_the_same_vm_and_live_completion_sees_locals() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set(
            "host-add",
            runtime
                .lua()
                .create_function(|_, (a, b): (i64, i64)| Ok(a + b))
                .unwrap(),
        )
        .unwrap();
    let s = runtime.session().unwrap();
    ready(&s);
    assert_eq!(values(&submit(&s, "(host-add 20 22)")), "42");
    submit(&s, "(local café {:answer (fn [] 42)})");
    assert!(s.complete("caf", "caf").unwrap().contains(&"café".into()));
    assert!(
        s.complete("café.a", "(café.a")
            .unwrap()
            .contains(&"café.answer".into())
    );
    assert!(
        s.complete("str", "(str")
            .unwrap()
            .contains(&"string".into())
    );
    assert!(s.complete(",he", ",he").unwrap().contains(&",help".into()));
}

#[test]
fn extensions_supply_completion_help_and_custom_inspection() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    submit(
        &s,
        r#"(repl.use {:name :test
 :exports {:salute (fn [name] (.. "Hi " name))}
 :docs {:salute {:args [:name] :doc "Say hello."}}
 :inspectors [{:name "Task" :test (fn [x] (and (= :table (type x)) x.task))
               :inspect (fn [x] (.. "state: " x.state))}]})"#,
    );
    assert_eq!(values(&submit(&s, "(salute :Ada)")), "\"Hi Ada\"");
    assert!(s.complete("sal", "sal").unwrap().contains(&"salute".into()));
    let help = values(&submit(&s, "(h salute)"));
    assert!(help.contains("(salute name)"), "{help}");
    assert!(help.contains("Say hello."), "{help}");
    assert_eq!(
        values(&submit(&s, "(i {:task true :state :ready})")),
        "Task\nstate: ready"
    );
}

#[test]
fn failed_extension_validation_leaves_exports_uninstalled() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    let errors = submit(
        &s,
        "(repl.use {:name :invalid :exports {:unique-export 42} :inspectors [{:name :broken}]})",
    );
    assert!(matches!(&errors[0], Event::Error { .. }));
    assert!(
        !s.complete("unique-export", "unique-export")
            .unwrap()
            .contains(&"unique-export".into())
    );
    assert_eq!(values(&submit(&s, "(= nil _G.unique-export)")), "true");
}

#[test]
fn completion_and_validation_do_not_evaluate_input() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    submit(&s, "(var calls 0)");
    for (source, expected) in [
        ("(+ 1", true),
        ("[1 2", true),
        ("\"hello", true),
        ("; comment (", false),
        ("\"(\"", false),
        ("{:a 1}", false),
        ("(]", false),
        ("'", false),
        ("#(", true),
    ] {
        assert_eq!(s.incomplete(source).unwrap(), expected, "{source}");
    }
    assert!(!s.incomplete("(set calls (+ calls 1))").unwrap());
    s.complete("cal", "(set cal").unwrap();
    assert_eq!(values(&submit(&s, "calls")), "0");
}

#[test]
fn result_history_keeps_nil_and_false_and_expires_old_values() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    assert_eq!(values(&submit(&s, "nil")), "nil");
    assert_eq!(values(&submit(&s, "false")), "false");
    assert_eq!(values(&submit(&s, "(v 1)")), "nil");
    assert_eq!(values(&submit(&s, "(v 2)")), "false");
    for n in 0..101 {
        submit(&s, &n.to_string());
    }
    let errors = submit(&s, "(v 1)");
    assert!(
        matches!(&errors[0],Event::Error {message,..} if message.contains("no retained result"))
    );
    assert_eq!(s.next_result().unwrap(), 106);
}

#[test]
fn cancelling_an_incomplete_form_preserves_previous_bindings() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    submit(&s, "(local preserved 42)");
    assert!(matches!(
        s.advance(Submission::Source("(+ preserved\n")).unwrap(),
        Event::Read { depth: 1 }
    ));
    assert!(matches!(
        s.advance(Submission::CancelInput).unwrap(),
        Event::Error { .. }
    ));
    ready(&s);
    assert_eq!(values(&submit(&s, "preserved")), "42");
    assert_eq!(s.advance(Submission::Eof).unwrap(), Event::Finished);
}

#[test]
fn rendering_and_completion_offsets_preserve_unicode() {
    use fino::terminal::{completion_start, paint};
    let line = "(print café.an";
    assert_eq!(&line[completion_start(line, line.len())..], "café.an");
    assert_eq!(completion_start(",he", 3), 0);
    let source = "{:greeting \"héllo 🦀\" :value 42} ; café";
    let rendered = paint(source, true);
    let mut stripped = String::new();
    let mut chars = rendered.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            stripped.push(c);
        }
    }
    assert_eq!(stripped, source);
    assert_eq!(paint(source, false), source);
}

#[test]
fn session_admission_and_event_protocol_reject_silent_input_loss() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    assert!(r.session().is_err(), "only one session may own this VM");
    assert!(s.advance(Submission::Source("42\n")).is_err());
    ready(&s);
    assert!(matches!(
        s.advance(Submission::Source("42\n")).unwrap(),
        Event::Values(_)
    ));
    assert!(s.advance(Submission::Source("99\n")).is_err());
    ready(&s);
    assert_eq!(s.advance(Submission::Eof).unwrap(), Event::Finished);
    let next = r.session().unwrap();
    ready(&next);
    assert_eq!(values(&submit(&next, "(+ 20 22)")), "42");
}

#[test]
fn review_user_yields_are_recoverable_and_child_coroutines_still_work() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    assert_eq!(values(&submit(&s, "(coroutine.isyieldable)")), "false");
    for source in [
        "(coroutine.yield)",
        "(coroutine.yield {})",
        "(coroutine.yield \"read\" 0)",
    ] {
        let events = submit(&s, source);
        assert!(
            matches!(&events[0],Event::Error {kind,message,..} if kind=="Runtime" && message.contains("cannot yield")),
            "{events:?}"
        );
        assert_eq!(values(&submit(&s, "(+ 20 22)")), "42");
    }
    submit(
        &s,
        "(local child (coroutine.create (fn [] (coroutine.yield 21) 42)))",
    );
    assert_eq!(values(&submit(&s, "(coroutine.resume child)")), "true\t21");
    assert_eq!(values(&submit(&s, "(coroutine.resume child)")), "true\t42");
    assert_eq!(s.advance(Submission::Eof).unwrap(), Event::Finished);
    assert!(s.advance(Submission::Continue).is_err());
    let next = r.session().unwrap();
    ready(&next);
}

#[test]
fn review_completion_metamethod_errors_do_not_escape_or_damage_the_session() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    submit(
        &s,
        "(local t (setmetatable {} {:__pairs (fn [] (error :boom))}))",
    );
    assert!(s.complete("t.", "t.").unwrap().is_empty());
    assert_eq!(values(&submit(&s, "(+ 20 22)")), "42");
}

#[test]
fn review_cancellation_has_a_distinct_kind_and_zero_values_do_not_occupy_history() {
    let r = Runtime::new().unwrap();
    let s = r.session().unwrap();
    ready(&s);
    assert!(matches!(
        s.advance(Submission::Source("(+ 1\n")).unwrap(),
        Event::Read { .. }
    ));
    assert_eq!(
        s.advance(Submission::CancelInput).unwrap(),
        Event::Error {
            kind: "InputCancelled".into(),
            message: "input cancelled".into(),
            diagnostic: Default::default(),
        }
    );
    ready(&s);
    assert_eq!(values(&submit(&s, "42")), "42");
    assert_eq!(values(&submit(&s, "(values)")), "");
    assert_eq!(s.next_result().unwrap(), 2);
    assert_eq!(values(&submit(&s, "(v)")), "42");
}

#[test]
fn review_terminal_startup_errors_require_a_fresh_runtime() {
    use fino::terminal::{self, Options};
    let dir = tempfile::tempdir().unwrap();
    let init = dir.path().join("bad.fnl");
    std::fs::write(&init, "(error :startup-failure)").unwrap();
    let r = Runtime::new().unwrap();
    let error = terminal::run(
        &r,
        Options {
            no_init: true,
            init_files: vec![init],
            ..Options::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("startup-failure"));
    assert!(r.session().is_err());
    assert!(Runtime::new().unwrap().session().is_ok());
}
