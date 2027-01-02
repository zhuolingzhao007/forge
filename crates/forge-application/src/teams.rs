use crate::agents::AgentRegistry;

use forge_domain::*;

use forge_store::Storage;

use serde::Deserialize;

use std::path::Path;

use std::sync::Arc;

pub(crate) fn validate_team_id(id: &str) -> Result<(), ForgeError> {
    let id = id.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(ForgeError::InvalidInput(
            "team id must be 1-128 characters".into(),
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(ForgeError::InvalidInput(format!(
            "team id '{id}' may only contain letters, digits, '.', '_', '-' and ':'"
        )));
    }
    Ok(())
}

pub fn compute_team_revision_hash(revision: &TeamRevision) -> String {
    let mut blank = revision.clone();
    blank.content_hash.clear();
    let canonical = serde_json::to_string(&blank).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}

#[path = "teams_manifest.rs"]
mod manifest;

use manifest::*;

mod definitions;
#[allow(unused_imports)]
pub(crate) use definitions::*;
mod instances;
#[allow(unused_imports)]
pub(crate) use instances::*;

pub struct TeamService {
    storage: Arc<Storage>,
}

impl TeamService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }
}

#[cfg(test)]
#[path = "teams_tests.rs"]
mod tests;
