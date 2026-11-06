use std::io::Write;
use std::process::{Command, Stdio};

use fino::{Event, Runtime, Session, Submission, presentation::Pager};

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

#[test]
fn paging_uses_live_values_and_documents_without_occupying_result_history() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    assert_eq!(
        session.advance(Submission::Continue).unwrap(),
        Event::Read { depth: 0 }
    );
    submit(&session, "(local saved {:value 1})");
    submit(&session, "saved");
    submit(&session, "(set saved.value 42)");
    let next = session.next_result().unwrap();
    let events = submit(&session, "(page (v 2))");
    assert_eq!(
        events,
        [Event::Page("{:value 42}".into()), Event::Values(vec![])]
    );
    assert_eq!(session.next_result().unwrap(), next);
    assert_eq!(
        submit(&session, "(= saved (v 2))"),
        [Event::Values(vec!["true".into()])]
    );
    let help = submit(&session, "(page (h))");
    assert!(matches!(&help[0], Event::Page(text) if text.starts_with("Fino\n")));
    let inspection = submit(&session, "(page (i saved))");
    assert!(
        matches!(&inspection[0], Event::Page(text) if text.contains("Type: table\nValue: {:value 42}"))
    );
    for (source, expected) in [("nil", "nil"), ("false", "false")] {
        submit(&session, source);
        assert_eq!(
            submit(&session, "(page (v))")[0],
            Event::Page(expected.into())
        );
    }
    assert!(
        session
            .complete("pag", "(pag")
            .unwrap()
            .contains(&"page".into())
    );
    assert_eq!(session.advance(Submission::Eof).unwrap(), Event::Finished);
}

#[test]
fn presentation_follows_the_form_in_order_and_survives_later_errors() {
    let runtime = Runtime::new().unwrap();
    let session = runtime.session().unwrap();
    session.advance(Submission::Continue).unwrap();
    submit(&session, "(local saved 21) (macro twice [x] `(+ ,x ,x))");
    let events = submit(
        &session,
        "(do (page :first) (page :second) (error :after-pages))",
    );
    assert!(
        matches!(events.as_slice(), [Event::Page(a), Event::Page(b), Event::Error { message, .. }] if a == "\"first\"" && b == "\"second\"" && message.contains("after-pages")),
        "{events:?}"
    );
    assert_eq!(
        submit(&session, "(twice saved)"),
        [Event::Values(vec!["42".into()])]
    );
    let events = submit(
        &session,
        "(each [_ (ipairs (let [xs []] (for [n 1 33] (table.insert xs n)) xs))] (page nil))",
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Page(_)))
            .count(),
        32
    );
    assert!(
        matches!(events.last(), Some(Event::Error {message,..}) if message.contains("too many pending page requests")),
        "{events:?}"
    );
    assert_eq!(submit(&session, "42"), [Event::Values(vec!["42".into()])]);
}

#[test]
fn scripts_and_piped_repl_never_parse_or_launch_a_pager() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("page.lua", "require('repl').page({answer=42})"),
        ("page.fnl", "(page {:answer 42})"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .env("PAGER", "\"unterminated")
            .arg(name)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, b"{:answer 42}\n");
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .env("PAGER", "\"unterminated")
        .args(["--no-init", "--no-history"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"(page (h))\n42\n,exit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("Fino\n"), "{stdout}");
    assert!(stdout.ends_with("42\n"), "{stdout}");
    assert!(!stdout.contains('\x1b'));
}

#[test]
fn malformed_pager_commands_are_errors() {
    for command in ["", "  ", "''", "'unterminated"] {
        assert!(Pager::from_command(command).is_err(), "{command}");
    }
}
