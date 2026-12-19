pub mod error;
pub mod ids;
pub mod paths;
pub mod planning;
pub mod models;
pub mod task_graph;

pub use error::*;
pub use ids::*;
pub use models::*;
pub use task_graph::*;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
