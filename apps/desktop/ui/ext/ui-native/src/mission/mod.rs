//! Mission 2.0 adapter: kernel lives in `forge-mission`; this module keeps the
//! Pi SDK runtime bridge (planner/worker runner) and re-exports kernel APIs.

pub use forge_mission::*;

pub(crate) mod approval;
mod context_packet;
mod review;
pub mod runner;
mod verification;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod runner_e2e_tests;

#[cfg(test)]
mod real_verify_smoke;

#[cfg(test)]
mod live_e2e_tests;
