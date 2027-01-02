use crate::ForgeError;

/// Persisted verification outcome written after a verification run finishes.
#[derive(Debug, Clone)]
pub struct VerificationRecord {
    pub id: String,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub outcome: String,
    pub executed_level: String,
    pub plan_json: String,
    pub result_json: String,
    pub created_at: i64,
}

/// Narrow persistence port for verification caching and result journaling.
pub trait VerificationStore: Send + Sync {
    fn cache_get(&self, key: &str) -> Result<Option<(String, String)>, ForgeError>;
    fn cache_put(&self, key: &str, outcome: &str, result_json: &str) -> Result<(), ForgeError>;
    fn insert_verification(&self, record: &VerificationRecord) -> Result<(), ForgeError>;
}
