//! Writes `docs/reference` from the stdlib declarations and `reference/*.md`.
use std::fs;

#[path = "../tests/support/reference.rs"]
mod reference;

fn main() {
    let built = reference::build();
    for (module, missing) in &built.missing {
        println!("{module} still needs:");
        for entry in missing {
            println!("  {entry}");
        }
    }
    if !built.problems.is_empty() {
        eprintln!("{}", built.problems.join("\n"));
        std::process::exit(1);
    }
    let dir = reference::pages_dir();
    fs::create_dir_all(&dir).unwrap();
    for entry in fs::read_dir(&dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if !built.pages.contains_key(&name) {
            fs::remove_file(entry.path()).unwrap();
        }
    }
    for (file, page) in &built.pages {
        fs::write(dir.join(file), page).unwrap();
    }
    println!("wrote {} pages", built.pages.len());
}
