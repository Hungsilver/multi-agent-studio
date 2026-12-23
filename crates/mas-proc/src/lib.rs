//! Process helpers shared by terminal, AI, git and apps modules.

pub mod env;
pub mod job;
pub mod run;

pub use env::{enriched_env, enriched_path, find_in_path};
pub use job::{kill_tree, terminate_pid, JobGroup};
pub use run::{command, run_capture, Captured};

/// `CREATE_NO_WINDOW`: never flash a console window for background processes.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
