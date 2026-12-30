//! Random task programs behave the same on the native scheduler as on the
//! Luau scheduler it replaced.
//!
//! `fixtures/task-reference.luau` is `@fino/task` as it was before its core
//! moved to Rust, but for the lines it marks as changed, where the native one
//! is meant to differ. `fixtures/task-differential.luau` runs one random
//! program on a task module and returns a transcript of it.

use fino::{
    InlineLanguage, InterruptHandle,
    mlua::{self, Function, Lua, Table, Value},
};

const REFERENCE: &str = include_str!("fixtures/task-reference.luau");
const PROGRAM: &str = include_str!("fixtures/task-differential.luau");

struct Schedulers {
    // Keeps the VM alive.
    _lua: Lua,
    run: Function,
    native: Table,
    reference: Table,
    standard: Table,
    collect: Function,
}

fn schedulers() -> mlua::Result<Schedulers> {
    let lua = Lua::new();
    let standard = fino::standard_context(&lua, InterruptHandle::default())?;
    let load = |source: &str| fino::load_inline(&lua, InlineLanguage::Luau, source);
    let native: Table = load("return require('@fino/task')")?.call(())?;
    let require: Function = load("return require")?.call(())?;
    // The reference reports errors under the module's own name, as it did
    // when it was the module.
    let environment = lua.create_table()?;
    environment.raw_set("require", require)?;
    let fallback = lua.create_table()?;
    fallback.raw_set("__index", lua.globals())?;
    environment.set_metatable(Some(fallback))?;
    let reference: Table = lua
        .load(REFERENCE)
        .set_name("@@fino/task.luau")
        .set_environment(environment)
        .call(())?;
    let run: Function = load(PROGRAM)?.call(())?;
    let collect: Function = lua.globals().get("collectgarbage")?;
    Ok(Schedulers {
        _lua: lua,
        collect,
        run,
        native,
        reference,
        standard,
    })
}

/// Where two transcripts part, with a few lines before it.
fn difference(native: &str, reference: &str) -> String {
    let native: Vec<&str> = native.lines().collect();
    let reference: Vec<&str> = reference.lines().collect();
    let at = native
        .iter()
        .zip(&reference)
        .position(|(left, right)| left != right)
        .unwrap_or(native.len().min(reference.len()));
    let from = at.saturating_sub(12);
    let mut report = format!("first difference at line {}\n", at + 1);
    for line in &native[from..at] {
        report.push_str(&format!("    {line}\n"));
    }
    for (name, lines) in [("native", &native), ("reference", &reference)] {
        report.push_str(&format!("{name}:\n"));
        for line in lines.iter().skip(at).take(8) {
            report.push_str(&format!("    {line}\n"));
        }
    }
    report
}

fn compare(schedulers: &Schedulers, seed: u32, standard: bool) -> mlua::Result<usize> {
    let context = if standard {
        Value::Table(schedulers.standard.clone())
    } else {
        Value::Nil
    };
    let transcript = |task: &Table| {
        let always = setting("FINO_TASK_COLLECT").is_some();
        let arguments = (task, seed, &context, &schedulers.collect, always);
        schedulers.run.call::<String>(arguments)
    };
    let native = transcript(&schedulers.native)?;
    let reference = transcript(&schedulers.reference)?;
    assert!(
        native == reference,
        "seed {seed} (standard clock: {standard}): {}",
        difference(&native, &reference)
    );
    Ok(native.lines().count())
}

fn setting(name: &str) -> Option<u32> {
    std::env::var(name).ok()?.parse().ok()
}

/// The seeds a normal run takes. `FINO_TASK_FROM` and `FINO_TASK_PROGRAMS`
/// choose others for a longer session, and `FINO_TASK_COLLECT=1` runs a full
/// collection at every step of every program.
fn seeds(programs: u32) -> std::ops::Range<u32> {
    let from = setting("FINO_TASK_FROM").unwrap_or(1);
    from..from + setting("FINO_TASK_PROGRAMS").unwrap_or(programs)
}

#[test]
fn random_programs_on_a_scripted_clock_match_the_reference_scheduler() -> mlua::Result<()> {
    let schedulers = schedulers()?;
    let mut steps = 0;
    for seed in seeds(6000) {
        steps += compare(&schedulers, seed, false)?;
    }
    // The programs do real work: tens of recorded steps each.
    let programs = seeds(6000).len();
    assert!(
        steps > programs * 50,
        "{steps} steps in {programs} programs"
    );
    Ok(())
}

#[test]
fn random_programs_on_the_standard_clock_match_the_reference_scheduler() -> mlua::Result<()> {
    let schedulers = schedulers()?;
    let mut steps = 0;
    for seed in seeds(3000) {
        steps += compare(&schedulers, seed, true)?;
    }
    let programs = seeds(3000).len();
    assert!(
        steps > programs * 30,
        "{steps} steps in {programs} programs"
    );
    Ok(())
}
