//! Fino: an embeddable Lua/Fennel runtime and a Fennel interactive frontend.
//!
//! Start with [`Runtime::new`], register host bindings through [`Runtime::lua`],
//! then run a script with [`Runtime::run_file`] or start [`terminal::run`].
//! Use [`terminal::run_with_results`] to inspect live script returns in the REPL.
//! [`Runtime::check_file`] compiles without calling the script's runtime body.
//! [`Runtime::compile_file`] returns the generated Lua source as bytes.
//! Custom frontends drive [`Session`] through [`Submission`] and [`Event`].
//! Every runtime includes `require("fino.process")` for bounded Unix argv capture
//! or explicitly inherited host stdout/stderr. Child stdin is EOF or supplied bytes.
//! `require("fino.fs")` provides explicit native directory creation.
//! `require("fino.cli")` lazily loads pure-Lua argument parsing/help without host exit.
//! `require("fino.json")` lazily loads pure-Lua JSON with explicit null/containers.
//! `require("fino.toml")` lazily loads pure-Lua TOML with explicit temporal kinds.
//! [`ProjectFile`] selects a project without evaluation. [`FennelProject`] loads
//! executable config explicitly and retains ordinary task closures in its Runtime.
//! The embedding walkthrough is in `docs/embedding.md`; no provider is required.
mod cli;
pub mod diagnostic;
pub mod fennel_project;
mod fs;
pub mod interrupt;
mod json;
pub mod object;
pub mod output;
pub mod presentation;
mod process;
pub mod project;
pub mod runtime;
pub mod terminal;
mod toml_codec;

pub use diagnostic::{Diagnostic, DiagnosticError, SourceLocation, StackFrame};
pub use fennel_project::{FennelProject, FennelTask, ProjectFile, ProjectFormat};
pub use interrupt::{InterruptHandle, Interrupted};
pub use object::{MemberKind, ObjectMember, ObjectType, ReplObject};
pub use output::{Output, OutputConnection};
pub use project::{Project, Task};
pub use runtime::{Event, Runtime, ScriptLanguage, Session, Submission};
