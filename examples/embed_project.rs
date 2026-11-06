//! Explicit Fennel project loading in a public host: PROJECT TASK [ARGS...].
//! The host owns output/signals; like embed.rs this example installs no handlers.
use std::path::PathBuf;

use fino::{DiagnosticError, ProjectFile, Runtime, terminal};

fn main() {
    if let Err(error) = run() {
        if let Some(report) = error
            .downcast_ref::<mlua::Error>()
            .and_then(|e| e.downcast_ref::<DiagnosticError>())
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
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(
        args.next()
            .ok_or("usage: embed_project PROJECT TASK [ARGS...]")?,
    );
    let name = args
        .next()
        .ok_or("usage: embed_project PROJECT TASK [ARGS...]")?;
    let file = ProjectFile::select(&path)?; // filesystem inspection only
    let runtime = Runtime::new()?;
    let connection = runtime.output().attach_stdout()?;
    let result = (|| {
        let project = file.load_fennel(&runtime)?;
        project.configure()?;
        project.invoke(&name, &args.collect::<Vec<_>>())
    })();
    let drained = connection.close(); // also drain retained effects on failure
    let values = result?;
    drained?;
    terminal::run_with_results(
        &runtime,
        terminal::Options {
            no_init: true,
            no_history: true,
            ..Default::default()
        },
        &values,
    )?;
    Ok(())
}
