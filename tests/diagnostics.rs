use fino::{Diagnostic, DiagnosticError, Event, Runtime, Session, Submission};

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
            Event::Read { .. } => panic!("unexpected continuation"),
            _ => events.push(event),
        }
        event = session.advance(Submission::Continue).unwrap();
    }
}

fn failure(events: &[Event]) -> (&str, &str, &Diagnostic) {
    events
        .iter()
        .find_map(|event| match event {
            Event::Error {
                kind,
                message,
                diagnostic,
            } => Some((kind.as_str(), message.as_str(), diagnostic)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no failure: {events:?}"))
}

#[test]
fn compile_and_parse_locations_follow_exact_input_bytes_across_forms() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let events = submit(&session, "(local café 1)\n(+ café missing)");
    let (kind, message, diagnostic) = failure(&events);
    assert_eq!(kind, "Compile");
    assert_eq!(message, "unknown identifier: missing");
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (&*loc.filename, loc.line, loc.column),
        ("<repl:1>", 2, Some(9))
    );
    assert_eq!(loc.source_line.as_deref(), Some("(+ café missing)"));
    assert!(!diagnostic.notes.is_empty());
    assert!(diagnostic.frames.is_empty());

    let events = submit(&session, "café (+ 1 2) (]");
    let (kind, _, diagnostic) = failure(&events);
    assert_eq!(kind, "Parse");
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (&*loc.filename, loc.line, loc.column),
        ("<repl:2>", 1, Some(15))
    );
    assert_eq!(loc.source_line.as_deref(), Some("café (+ 1 2) (]"));
    assert_eq!(
        submit(&session, "(+ café 41)"),
        vec![Event::Values(vec!["42".into()])]
    );
}

#[test]
fn bare_strings_without_end_metadata_preserve_following_form_coordinates() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    assert_eq!(
        submit(&session, "\"é🙂\" \"second\""),
        [
            Event::Values(vec!["\"é🙂\"".into()]),
            Event::Values(vec!["\"second\"".into()])
        ]
    );
    let events = submit(&session, "\"漢\" (+ 1 missing)");
    assert_eq!(events[0], Event::Values(vec!["\"漢\"".into()]));
    let (kind, _, diagnostic) = failure(&events);
    assert_eq!(kind, "Compile");
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!((loc.line, loc.column), (1, Some(10)));
    assert_eq!(loc.source_line.as_deref(), Some("\"漢\" (+ 1 missing)"));
    assert_eq!(submit(&session, "42"), [Event::Values(vec!["42".into()])]);
}

#[test]
fn multiline_continuations_and_display_width_keep_the_caret_aligned() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    assert_eq!(
        session.advance(Submission::Source("(+ 1\n")).unwrap(),
        Event::Read { depth: 1 }
    );
    let events = submit(&session, " missing)");
    let (_, _, diagnostic) = failure(&events);
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (&*loc.filename, loc.line, loc.column),
        ("<repl:1>", 2, Some(2))
    );
    assert_eq!(loc.source_line.as_deref(), Some(" missing)"));

    let source = "\t(+ \"界\" missing)";
    let events = submit(&session, source);
    let (kind, message, diagnostic) = failure(&events);
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(loc.column, Some(9));
    let rendered = diagnostic.render(kind, message, false);
    assert!(
        rendered.contains("1 |     (+ \"界\" missing)"),
        "{rendered}"
    );
    let caret = rendered.lines().find(|line| line.contains('^')).unwrap();
    assert_eq!(caret.find('^'), Some(16), "{rendered}");
    assert!(!rendered.contains('\x1b'));
    assert!(
        diagnostic
            .render(kind, message, true)
            .contains("\x1b[1;31m")
    );
}

#[test]
fn runtime_traces_retain_old_definitions_and_omit_driver_frames() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    submit(&session, "(fn divide [x]\n  (/ x nil))");
    submit(&session, "(fn outer [x] (+ 1 (divide x)))");
    submit(&session, "(local unrelated {:value 42})");
    let events = submit(&session, "(outer 5)");
    let (kind, message, diagnostic) = failure(&events);
    assert_eq!(kind, "Runtime");
    assert!(message.contains("arithmetic"), "{message}");
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (&*loc.filename, loc.line, loc.column),
        ("<repl:1>", 2, None)
    );
    assert_eq!(loc.source_line.as_deref(), Some("  (/ x nil))"));
    assert_eq!(diagnostic.frames[0].name.as_deref(), Some("divide"));
    assert!(
        diagnostic
            .frames
            .iter()
            .any(|frame| frame.location.filename == "<repl:2>")
    );
    let rendered = diagnostic.render(kind, message, false);
    assert!(rendered.contains("Stack trace:"));
    for hidden in [
        "<fennel>",
        "<repl-support>",
        "<diagnostics>",
        "<repl-chunk:",
        "___replLocals___",
    ] {
        assert!(!rendered.contains(hidden), "{rendered}");
    }
    assert_eq!(
        submit(&session, "(+ 20 22)"),
        vec![Event::Values(vec!["42".into()])]
    );
    assert!(
        runtime
            .lua()
            .globals()
            .get::<mlua::Value>("debug")
            .unwrap()
            .is_nil()
    );
}

#[test]
fn host_callback_and_unprintable_errors_leave_the_session_usable() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set(
            "host-fail",
            runtime
                .lua()
                .create_function(|_, ()| {
                    Err::<(), _>(mlua::Error::external("native storage unavailable"))
                })
                .unwrap(),
        )
        .unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let events = submit(&session, "(host-fail)");
    let (kind, message, diagnostic) = failure(&events);
    assert_eq!(kind, "Runtime");
    assert!(message.contains("native storage unavailable"), "{message}");
    assert!(!message.contains("stack traceback"), "{message}");
    assert_eq!(
        diagnostic.location.as_ref().unwrap().source_line.as_deref(),
        Some("(host-fail)")
    );
    let events = submit(
        &session,
        "(error (setmetatable {} {:__tostring (fn [] (error :bad-printer))}))",
    );
    let (_, message, _) = failure(&events);
    assert_eq!(message, "<unprintable error value>");
    let events = submit(&session, "(error \"custom:7: keep this exact message\" 0)");
    assert_eq!(failure(&events).1, "custom:7: keep this exact message");
    let events = submit(&session, "(error (string.char 255) 0)");
    assert_eq!(failure(&events).1, "\u{fffd}");
    assert_eq!(
        submit(&session, "42"),
        vec![Event::Values(vec!["42".into()])]
    );
}

#[test]
fn file_sources_have_absolute_lines_and_script_errors_remain_structured() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let startup = dir.path().join("startup.fnl");
    session.filename(startup.to_str().unwrap()).unwrap();
    submit(
        &session,
        "; startup tools\n(local answer 42)\n\n(fn broken []\n  (+ answer nil))",
    );
    session.filename("<repl>").unwrap();
    let events = submit(&session, "(broken)");
    let (_, _, diagnostic) = failure(&events);
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(loc.filename, startup.to_str().unwrap());
    assert_eq!(loc.line, 5);
    assert_eq!(loc.source_line.as_deref(), Some("  (+ answer nil))"));
    assert_eq!(session.advance(Submission::Eof).unwrap(), Event::Finished);

    for (name, source, expected_kind, expected_line) in [
        (
            "fail.fnl",
            "(fn broken [x]\n  (+ 1 x))\n(broken nil)",
            "Runtime",
            2,
        ),
        (
            "fail.lua",
            "local function broken(x)\n  return 1 + x\nend\nreturn broken(nil)",
            "Runtime",
            2,
        ),
        ("parse.fnl", "(+ 1\n ]", "Parse", 2),
        ("compile.fnl", "(local a 1)\n(+ a unknown)", "Compile", 2),
        ("parse.lua", "local x = 1\nreturn )", "Parse", 2),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let error = runtime.run_file(&path, &[]).unwrap_err();
        let report = error
            .downcast_ref::<DiagnosticError>()
            .unwrap_or_else(|| panic!("{name}: {error}"));
        assert_eq!(report.kind, expected_kind, "{name}: {error}");
        let loc = report
            .diagnostic
            .location
            .as_ref()
            .unwrap_or_else(|| panic!("{name}: {error}"));
        assert_eq!(loc.filename, path.to_str().unwrap());
        assert_eq!(loc.line, expected_line, "{name}: {error}");
        assert!(loc.source_line.is_some(), "{name}: {error}");
        assert!(!error.to_string().contains("<fennel>"), "{name}: {error}");
    }
}

#[test]
fn parsing_startup_sources_does_not_evaluate_them() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let report = session
        .check_source("(error :must-not-run)\n(+ 1", "init.fnl")
        .unwrap()
        .unwrap();
    assert_eq!(report.kind, "Parse");
    assert_eq!(
        report.diagnostic.location.as_ref().unwrap().filename,
        "init.fnl"
    );
    assert!(
        report
            .diagnostic
            .location
            .as_ref()
            .unwrap()
            .source_line
            .as_ref()
            .unwrap()
            .contains("(+ 1")
    );
    assert!(
        session
            .check_source("(error :must-not-run)", "init.fnl")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        submit(&session, "42"),
        vec![Event::Values(vec!["42".into()])]
    );
}

#[test]
fn imported_module_failures_keep_their_own_phase_and_source() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new().unwrap();
    let fennel: mlua::Table = runtime
        .lua()
        .load("return require('fennel')")
        .eval()
        .unwrap();
    fennel
        .set("path", format!("{}/?.fnl", dir.path().display()))
        .unwrap();
    std::fs::write(
        dir.path().join("bad_module.fnl"),
        "; module\n(+ 1 undefined)",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("runtime_module.fnl"),
        "{:broken (fn [x]\n  (+ 1 x))}",
    )
    .unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let events = submit(&session, "(require :bad_module)");
    let (kind, _, diagnostic) = failure(&events);
    assert_eq!(kind, "Compile");
    let loc = diagnostic.location.as_ref().unwrap();
    assert!(loc.filename.ends_with("bad_module.fnl"));
    assert_eq!(loc.line, 2);
    assert_eq!(loc.source_line.as_deref(), Some("(+ 1 undefined)"));
    submit(&session, "(local tools (require :runtime_module))");
    let events = submit(&session, "(tools.broken nil)");
    let (kind, _, diagnostic) = failure(&events);
    assert_eq!(kind, "Runtime");
    let loc = diagnostic.location.as_ref().unwrap();
    assert!(loc.filename.ends_with("runtime_module.fnl"));
    assert_eq!(loc.line, 2);
    assert_eq!(loc.source_line.as_deref(), Some("  (+ 1 x))}"));
}

#[test]
fn macro_failures_preserve_the_cause_and_point_to_the_invocation() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    submit(&session, "(macro broken [] (error \"macro exploded\"))");
    let events = submit(&session, "(broken)");
    let (kind, message, diagnostic) = failure(&events);
    assert_eq!(kind, "Compile");
    assert_eq!(message, "macro exploded");
    let loc = diagnostic.location.as_ref().unwrap();
    assert_eq!(
        (&*loc.filename, loc.line, loc.column),
        ("<repl:2>", 1, Some(1))
    );
    assert_eq!(loc.source_line.as_deref(), Some("(broken)"));
    assert_eq!(
        submit(&session, "42"),
        vec![Event::Values(vec!["42".into()])]
    );
    assert!(
        runtime
            .lua()
            .globals()
            .get::<mlua::Value>("debug")
            .unwrap()
            .is_nil()
    );
}
