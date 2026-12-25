//! VEYQO core: shared types, IDs, errors, and interfaces.

pub mod config;
pub mod employee;
pub mod error;
pub mod ids;
pub mod session;
pub mod status;
pub mod task;

pub use config::{
    BossConfig, Config, EmployeeConfig, ProjectConfig, RemoteAccess, ResourceConfig,
    SecurityConfig, ServerConfig, WorkforceConfig,
};
pub use employee::{Availability, Employee};
pub use error::HarnessError;
pub use ids::{EmployeeId, RunId, SessionId, TaskId};
pub use session::AgentSession;
pub use status::{RunStatus, TaskStatus};
pub use task::Task;

/// Crate version, taken from Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
