//! Source-level import and bridge-route extraction and resolution (syntax-safe, no AST dependency).
//!
//! `FileImport.spec` carries a language scheme prefix:
//! - `rs:<use path>` (e.g. `rs:crate::a::b`, `rs:super::x`, `rs:self::y`) or `rs:mod:<name>` (`mod foo;`)
//! - `ts:<module specifier>` (static import/export-from/require/string-literal dynamic import)
//! - `py:<dotted module>` (leading `.` for relative imports)
//! - `go:<import path>` (Go import string)
//!
//! Bridge calls (`api("/...")` / route table keys) are NOT part of `FileImport`; they are
//! extracted separately by `bridge_links_from_sources` / `collect_bridge_links`.

mod bridge;
mod extract;
mod lex;
mod resolve;

use std::path::Path;

use forge_domain::ForgeError;

pub use bridge::{bridge_links_from_sources, collect_bridge_links};
pub(crate) use extract::compute_file_imports;
pub use extract::extract_imports_from_text;
pub use resolve::{is_internal_spec, resolve_import_spec, ImportResolver};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileImport {
    pub src_path: String,
    pub line: u32,
    pub spec: String,
}

pub(crate) fn default_file_imports<P: super::CodeGraphProvider + ?Sized>(
    provider: &P,
    root: &Path,
) -> Result<Vec<FileImport>, ForgeError> {
    let paths = provider.workspace_files(root)?;
    compute_file_imports(root, &paths)
}

#[cfg(test)]
#[path = "imports_tests.rs"]
mod imports_tests;
