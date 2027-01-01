//! Plugin manifests and registry for Forge extension capabilities.
//!
//! A plugin is a directory with a `plugin.toml` manifest declaring what the
//! plugin contributes: tools, prompt instructions, and/or an isolation provider
//! mode. Builtin manifests ship in `resources/plugins/`; user plugins live in
//! `<data_dir>/plugins/<id>/plugin.toml` and may override or add plugins.

pub mod manifest;
pub mod registry;

pub use manifest::*;
pub use registry::*;
