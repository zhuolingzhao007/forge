//! Mission 2.0 adapter: kernel lives in `forge-mission`; this module keeps the
//! Pi SDK runtime bridge (planner/worker runner) and re-exports kernel APIs.

pub use forge_mission::*;

pub mod runner;

#[cfg(test)]
mod tests;
