use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use fino::{Event, Output, Runtime, Session, Submission};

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
            Event::Read { depth } => panic!("unexpected continuation {depth}"),
            _ => events.push(event),
        }
        event = session.advance(Submission::Continue).unwrap();
    }
}
fn assert_interrupted(events: &[Event]) {
    assert!(
        matches!(events, [Event::Error {kind,message,..}] if kind == "Interrupted" && message == "evaluation interrupted"),
        "{events:?}"
    );
}

#[test]
fn lua_interruption_preserves_locals_macros_and_the_next_evaluation() {
    let runtime = Runtime::new().unwrap();
    let interrupt = runtime.interrupt_handle();
    assert!(
        !interrupt.request(),
        "idle requests must not affect future operations"
    );
    let callback = interrupt.clone();
    runtime
        .lua()
        .globals()
        .set(
            "request-interrupt",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(callback.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    submit(&session, "(local saved 21)");
    submit(&session, "(macro twice [x] `(+ ,x ,x))");
    for _ in 0..3 {
        assert_interrupted(&submit(&session, "(do (request-interrupt) (while true))"));
        assert_eq!(
            submit(&session, "(twice saved)"),
            vec![Event::Values(vec!["42".into()])]
        );
        assert!(!interrupt.is_requested());
    }
    assert_eq!(session.advance(Submission::Eof).unwrap(), Event::Finished);
}

#[test]
fn a_native_callback_can_cooperate_with_an_external_request() {
    let runtime = Runtime::new().unwrap();
    let interrupt = runtime.interrupt_handle();
    let callback = interrupt.clone();
    let (started, wait_started) = mpsc::channel();
    runtime
        .lua()
        .globals()
        .set(
            "native-wait",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    started.send(()).unwrap();
                    let deadline = std::time::Instant::now() + Duration::from_secs(3);
                    while std::time::Instant::now() < deadline {
                        callback.check()?;
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err::<(), _>(mlua::Error::external("test callback timed out"))
                })
                .unwrap(),
        )
        .unwrap();
    let request = std::thread::spawn(move || {
        wait_started.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(interrupt.request());
    });
    let session = runtime.session().unwrap();
    ready(&session);
    let events = submit(&session, "(native-wait)");
    request.join().unwrap();
    assert_interrupted(&events);
    assert_eq!(
        submit(&session, "(+ 20 22)"),
        vec![Event::Values(vec!["42".into()])]
    );
}

#[test]
fn both_script_languages_can_be_interrupted_and_run_again() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("wait.lua", "request_interrupt(); while true do end"),
        ("wait.fnl", "(request_interrupt) (while true)"),
    ] {
        let runtime = Runtime::new().unwrap();
        let callback = runtime.interrupt_handle();
        runtime
            .lua()
            .globals()
            .set(
                "request_interrupt",
                runtime
                    .lua()
                    .create_function(move |_, ()| {
                        callback.request();
                        Ok(())
                    })
                    .unwrap(),
            )
            .unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let error = runtime.run_file(&path, &[]).unwrap_err();
        assert!(
            error.downcast_ref::<fino::Interrupted>().is_some(),
            "{error}"
        );
        std::fs::write(
            &path,
            if name.ends_with(".lua") {
                "return 42"
            } else {
                "42"
            },
        )
        .unwrap();
        assert_eq!(
            runtime.run_file(&path, &[]).unwrap().front(),
            Some(&mlua::Value::Integer(42))
        );
    }
}

#[test]
fn output_is_shared_bounded_and_drained_on_close() {
    let output = Output::default();
    assert_eq!(
        output.emit("detached").unwrap_err().kind(),
        io::ErrorKind::NotConnected
    );
    let lines = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&lines);
    let connection = output
        .attach(move |line| {
            capture.lock().unwrap().push(line);
            Ok(())
        })
        .unwrap();
    assert!(output.attach(|_| Ok(())).is_err());
    let worker_output = output.clone();
    std::thread::spawn(move || worker_output.emit("background").unwrap())
        .join()
        .unwrap();
    output.emit("héllo 🦀\n").unwrap();
    assert_eq!(
        output.emit("x".repeat(65537)).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    connection.close().unwrap();
    assert_eq!(*lines.lock().unwrap(), vec!["background\n", "héllo 🦀\n"]);
    assert_eq!(
        output.emit("closed").unwrap_err().kind(),
        io::ErrorKind::NotConnected
    );
    output.attach(|_| Ok(())).unwrap().close().unwrap();
}

#[test]
fn output_backpressure_does_not_block_the_producer() {
    let output = Output::default();
    let (entered, started) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let mut first = true;
    let connection = output
        .attach(move |_| {
            if first {
                first = false;
                entered.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
            }
            Ok(())
        })
        .unwrap();
    output.emit("first").unwrap();
    started.recv_timeout(Duration::from_secs(3)).unwrap();
    for _ in 0..fino::output::OUTPUT_CAPACITY {
        output.emit("queued").unwrap();
    }
    let result = output.emit("too many");
    // Always release before assertions, so a test failure cannot strand a writer.
    release.send(()).unwrap();
    connection.close().unwrap();
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
}

#[test]
fn writer_failure_is_reported_and_lua_extensions_can_emit() {
    let output = Output::default();
    let connection = output
        .attach(|_| Err(io::Error::new(io::ErrorKind::BrokenPipe, "sink failed")))
        .unwrap();
    output.emit("line").unwrap();
    assert_eq!(
        connection.close().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    let runtime = Runtime::new().unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&lines);
    let connection = runtime
        .output()
        .attach(move |line| {
            capture.lock().unwrap().push(line);
            Ok(())
        })
        .unwrap();
    let session = runtime.session().unwrap();
    ready(&session);
    let events = submit(&session, "(repl.emit :from-fennel)");
    assert!(
        events.iter().all(|e| !matches!(e, Event::Error { .. })),
        "{events:?}"
    );
    connection.close().unwrap();
    assert_eq!(*lines.lock().unwrap(), vec!["from-fennel\n"]);
}
