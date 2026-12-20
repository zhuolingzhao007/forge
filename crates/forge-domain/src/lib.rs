pub mod agents;
pub mod artifacts;
pub mod collaboration;
pub mod conversations;
pub mod error;
pub mod ids;
pub mod paths;
pub mod planning;
pub mod models;
pub mod task_graph;
pub mod teams;

pub use agents::*;
pub use artifacts::*;
pub use collaboration::*;
pub use conversations::*;
pub use error::*;
pub use ids::*;
pub use models::*;
pub use task_graph::*;
pub use teams::*;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
