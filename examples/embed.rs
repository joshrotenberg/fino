use std::path::PathBuf;

use fino::{DiagnosticError, Runtime, terminal};

fn main() {
    if let Err(error) = run() {
        if let Some(report) = error
            .downcast_ref::<mlua::Error>()
            .and_then(|error| error.downcast_ref::<DiagnosticError>())
        {
            eprintln!(
                "{}",
                report
                    .diagnostic
                    .render(&report.kind, &report.message, false)
            );
        } else {
            eprintln!("{error}");
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    let version = runtime
        .lua()
        .create_function(|_, ()| Ok("example Rust host 0.1"))?;
    runtime.lua().globals().set("host-version", version)?;
    runtime
        .lua()
        .load(
            r#"
        local repl = require("repl")
        repl.doc(_G["host-version"], {
            args = {}, doc = "Return the embedded application's version."
        })
    "#,
        )
        .exec()?;
    let mut args = std::env::args().skip(1);
    let results = if let Some(script) = args.next() {
        // A script may emit application output. Drain/detach this sink before
        // terminal::run attaches its own; never keep two sinks alive at once.
        let connection = runtime.output().attach_stdout()?;
        let result = runtime.run_file(&PathBuf::from(script), &args.collect::<Vec<_>>());
        let drained = connection.close();
        let values = result?;
        drained?;
        Some(values)
    } else {
        None
    };
    // Try (host-version), workspace.<Tab>, (i workspace), or ,edit; then ,exit.
    // This example deliberately skips personal startup/history for repeatability.
    // Signal integration is the host's policy; see examples/live.rs for Unix SIGINT.
    let options = terminal::Options {
        no_init: true,
        no_history: true,
        ..Default::default()
    };
    match results {
        Some(values) => terminal::run_with_results(&runtime, options, &values),
        None => terminal::run(&runtime, options),
    }
}
