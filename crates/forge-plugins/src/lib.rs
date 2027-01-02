//! Plugin manifests and registry for Forge extension capabilities.
//!
//! A plugin is a directory with a `plugin.toml` manifest declaring what the
//! plugin contributes: tools, prompt instructions, and/or an isolation provider
//! mode. Builtin manifests ship in `resources/plugins/`; user plugins live in
//! `<data_dir>/plugins/<id>/plugin.toml` and may override or add plugins.

mod config;
mod install;
pub mod manifest;
mod manifest_v2;
pub mod registry;
mod registry_v2;

pub use config::*;
pub use install::*;
pub use manifest::*;
pub use registry::*;
