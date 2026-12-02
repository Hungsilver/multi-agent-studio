//! Multi-Agent Studio core: infrastructure shared by every module.

pub mod contracts;
pub mod error;
pub mod events;
pub mod module;
pub mod paths;
pub mod router;
pub mod secrets;
pub mod storage;
pub mod studio;
pub mod text;

pub use error::{AppError, Result};
pub use events::{Events, PushSink};
pub use module::{Ctx, Module, Studio, StudioBuilder};
pub use paths::Paths;
pub use router::{Args, Router};
pub use secrets::Secrets;
pub use storage::{Migration, Storage};

pub use async_trait::async_trait;

/// ISO-8601 UTC timestamp with milliseconds, matching `new Date().toISOString()`.
pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
