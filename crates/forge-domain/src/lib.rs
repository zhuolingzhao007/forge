pub mod agents;
pub mod org;
mod team_policies;
pub mod artifacts;
pub mod collaboration;
pub mod conversations;
pub mod error;
pub mod evolution;
pub mod execution;
pub mod fabric;
pub mod ids;
pub mod lab;
pub mod observations;
pub mod observability;
pub mod paths;
pub mod planning;
pub mod project_index;
pub mod verification;
pub mod models;
pub mod task_graph;
pub mod teams;

pub use agents::*;
pub use org::*;
pub use artifacts::*;
pub use collaboration::*;
pub use conversations::*;
pub use error::*;
pub use evolution::*;
pub use execution::*;
pub use fabric::*;
pub use ids::*;
pub use lab::*;
pub use models::*;
pub use observations::*;
pub use observability::*;
pub use project_index::*;
pub use task_graph::*;
pub use teams::*;
pub use verification::*;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
