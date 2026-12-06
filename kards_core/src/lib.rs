//! KARDS headless core, Rust port.
//!
//! The Python implementation interprets transpiled blueprints as `while True: if pc == N:` state machines with a
//! `dict`-backed object model (about 10M Python calls for a 33-action match). This crate keeps the same architecture -
//! blueprint bytecode is still interpreted, not hand-ported - but executes a flat IR over an arena of tagged values,
//! so a blueprint node costs a few machine instructions instead of a dozen Python calls.
//!
//! Layout:
//!   value.rs  tagged values, interned names, object/list arena
//!   ir.rs     the instruction set the Python transpiler emits
//!   vm.rs     the interpreter loop and the host-primitive boundary
//!   py.rs     the PyO3 module (`import kards_core`), behind the `python` feature

pub mod carddb;
pub mod ai;
pub mod classvars;
pub mod codec;
pub mod host_invoke;
pub mod ir;
pub mod ir_load;
pub mod value;
pub mod prims;
pub mod session;
pub mod start_info;
pub mod state;
pub mod triggers;
pub mod vm;

#[cfg(feature = "python")]
mod py;

/// Crate version, also exposed to Python so the host can assert it loaded the expected build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
