//! VEYQO core: shared types, IDs, errors, and interfaces.

pub mod config;
pub mod employee;
pub mod error;
pub mod event;
pub mod ids;
pub mod run;
pub mod session;
pub mod status;
pub mod task;

pub use config::{
    AdapterConfig, BossConfig, Config, EmployeeConfig, ProjectConfig, ProviderConfig, RemoteAccess,
    ResourceConfig, SecurityConfig, ServerConfig, VerificationConfig, WorkforceConfig,
};
pub use employee::{Availability, Employee};
pub use error::HarnessError;
pub use event::Event;
pub use ids::{EmployeeId, EventId, RunId, SessionId, TaskId};
pub use run::Run;
pub use session::AgentSession;
pub use status::{RunStatus, TaskStatus};
pub use task::Task;

/// Crate version, taken from Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
