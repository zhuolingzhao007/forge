//! Content-addressed artifact store (Forge 2.0 section 6).
//!
//! Bytes are written through `objects/staging/` and published atomically to
//! `objects/b3/<first two hex>/<rest>` (BLAKE3). Metadata is kept in SQLite via
//! `forge-store`; identical bytes share one immutable object file.

use forge_domain::{
    now_millis, Artifact, ArtifactId, ArtifactKind, ArtifactRepository, ForgeError,
};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod cas;
pub use cas::{diff_leaf_maps, CaptureOptions, CasGcReport, ObjectStore, SnapshotIntegrity, DEFAULT_OBJECT_MAX_BYTES};

pub const DEFAULT_MAX_ARTIFACT_BYTES: u64 = 50 * 1024 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;

pub struct ArtifactStore {
    root: PathBuf,
    storage: Arc<dyn ArtifactRepository>,
    max_bytes: u64,
}

impl ArtifactStore {
    pub fn new(data_dir: impl AsRef<Path>, storage: Arc<dyn ArtifactRepository>) -> Self {
        Self {
            root: data_dir.as_ref().join("objects"),
            storage,
            max_bytes: DEFAULT_MAX_ARTIFACT_BYTES,
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes.max(1);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn storage(&self) -> &Arc<dyn ArtifactRepository> {
        &self.storage
    }

    fn validate_content_id(content_id: &str) -> Result<(), ForgeError> {
        if content_id.len() != 64 || !content_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ForgeError::InvalidInput(format!(
                "invalid BLAKE3 content id: {content_id}"
            )));
        }
        Ok(())
    }

    pub fn object_path_for(&self, content_id: &str) -> Result<PathBuf, ForgeError> {
        Self::validate_content_id(content_id)?;
        let lower = content_id.to_ascii_lowercase();
        Ok(self.root.join("b3").join(&lower[..2]).join(&lower[2..]))
    }

    pub fn has_object(&self, content_id: &str) -> bool {
        self.object_path_for(content_id)
            .map(|p| p.is_file())
            .unwrap_or(false)
    }

    /// Stream bytes into staging, hash them, enforce the size limit and publish
    /// the immutable object. Returns `(content_id, size_bytes, Some(staged))`
    /// with `staged` still present when the caller needs to publish it.
    fn stage_reader<R: Read>(&self, mut reader: R) -> Result<(String, u64, PathBuf), ForgeError> {
        let staging_dir = self.root.join("staging");
        std::fs::create_dir_all(&staging_dir)?;
        let staged = staging_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        let file = OpenOptions::new().write(true).create_new(true).open(&staged)?;
        let mut writer = BufWriter::new(file);
        let mut hasher = blake3::Hasher::new();
        let mut buffer = [0u8; COPY_BUFFER_BYTES];
        let mut total: u64 = 0;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > self.max_bytes {
                drop(writer);
                let _ = std::fs::remove_file(&staged);
                return Err(ForgeError::InvalidInput(format!(
                    "artifact exceeds maximum size of {} bytes",
                    self.max_bytes
                )));
            }
            hasher.update(&buffer[..read]);
            writer.write_all(&buffer[..read])?;
        }
        writer.flush()?;
        let file = writer.into_inner().map_err(|e| ForgeError::Other(e.to_string()))?;
        file.sync_all()?;
        drop(file);
        let content_id = hasher.finalize().to_hex().to_string();
        Ok((content_id, total, staged))
    }

    fn publish(&self, staged: &Path, content_id: &str) -> Result<PathBuf, ForgeError> {
        let dest = self.object_path_for(content_id)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dest.is_file() {
            let _ = std::fs::remove_file(staged);
            return Ok(dest);
        }
        match std::fs::rename(staged, &dest) {
            Ok(()) => Ok(dest),
            Err(err) => {
                // Another writer may have published the same content concurrently.
                if dest.is_file() {
                    let _ = std::fs::remove_file(staged);
                    Ok(dest)
                } else {
                    let _ = std::fs::remove_file(staged);
                    Err(err.into())
                }
            }
        }
    }

    pub fn put_bytes(
        &self,
        bytes: &[u8],
        kind: ArtifactKind,
        media_type: &str,
        metadata: Value,
    ) -> Result<Artifact, ForgeError> {
        self.put_reader(Cursor::new(bytes), kind, media_type, metadata)
    }

    pub fn put_file(
        &self,
        path: impl AsRef<Path>,
        kind: ArtifactKind,
        media_type: &str,
        metadata: Value,
    ) -> Result<Artifact, ForgeError> {
        let file = File::open(path.as_ref())?;
        self.put_reader(file, kind, media_type, metadata)
    }

    pub fn put_reader<R: Read>(
        &self,
        reader: R,
        kind: ArtifactKind,
        media_type: &str,
        metadata: Value,
    ) -> Result<Artifact, ForgeError> {
        let (content_id, size_bytes, staged) = self.stage_reader(reader)?;
        if let Some(existing) = self.storage.find_artifact_by_content(&content_id, kind)? {
            // Repair a missing object file from the staged bytes, then drop staging.
            self.publish(&staged, &content_id)?;
            self.register_cas_object(&content_id, existing.size_bytes)?;
            return Ok(existing);
        }
        self.publish(&staged, &content_id)?;
        let artifact = Artifact {
            id: ArtifactId::new(),
            content_id,
            kind,
            media_type: media_type.to_string(),
            size_bytes,
            metadata,
            created_at: now_millis(),
        };
        let content_id_for_cas = artifact.content_id.clone();
        let size_for_cas = artifact.size_bytes;
        match self.storage.insert_artifact(&artifact) {
            Ok(()) => {
                self.register_cas_object(&content_id_for_cas, size_for_cas)?;
                Ok(artifact)
            }
            Err(err) => {
                // Another process may have inserted the same content+kind concurrently.
                if let Some(existing) = self.storage.find_artifact_by_content(&content_id_for_cas, kind)? {
                    self.register_cas_object(&existing.content_id, existing.size_bytes)?;
                    return Ok(existing);
                }
                Err(err.into())
            }
        }
    }

    /// Keep the shared CAS index (`cas_objects`) in sync so Fabric snapshots
    /// and artifacts share one physical object namespace.
    fn register_cas_object(&self, content_id: &str, size_bytes: u64) -> Result<(), ForgeError> {
        if let Some(id) = forge_domain::ContentId::parse_hex(content_id) {
            self.storage.ensure_cas_object(&id, "blob", size_bytes, "uncompressed")?;
        }
        Ok(())
    }

    pub fn metadata(&self, id: &ArtifactId) -> Result<Artifact, ForgeError> {
        self.storage
            .get_artifact(id.as_str())?
            .ok_or_else(|| ForgeError::InvalidInput(format!("artifact not found: {id}")))
    }

    pub fn metadata_opt(&self, id: &ArtifactId) -> Result<Option<Artifact>, ForgeError> {
        Ok(self.storage.get_artifact(id.as_str())?)
    }

    pub fn read(&self, id: &ArtifactId) -> Result<Vec<u8>, ForgeError> {
        let artifact = self.metadata(id)?;
        self.read_content(&artifact.content_id, 0, usize::MAX)
    }

    pub fn read_range(&self, id: &ArtifactId, start: u64, len: usize) -> Result<Vec<u8>, ForgeError> {
        let artifact = self.metadata(id)?;
        self.read_content(&artifact.content_id, start, len)
    }

    pub fn read_content(&self, content_id: &str, start: u64, len: usize) -> Result<Vec<u8>, ForgeError> {
        let path = self.object_path_for(content_id)?;
        let mut file = File::open(&path).map_err(|e| {
            ForgeError::InvalidInput(format!("artifact object missing ({}): {e}", path.display()))
        })?;
        if start > 0 {
            let size = file.metadata()?.len();
            if start >= size {
                return Ok(Vec::new());
            }
            file.seek(SeekFrom::Start(start))?;
        }
        let mut out = Vec::new();
        let mut take = std::io::Read::by_ref(&mut file).take(len as u64);
        let _ = take.read_to_end(&mut out)?;
        Ok(out)
    }

    pub fn retain(
        &self,
        artifact_id: &ArtifactId,
        owner_kind: &str,
        owner_id: &str,
    ) -> Result<(), ForgeError> {
        self.storage
            .retain_artifact(artifact_id.as_str(), owner_kind, owner_id, now_millis())?;
        Ok(())
    }

    pub fn release(
        &self,
        artifact_id: &ArtifactId,
        owner_kind: &str,
        owner_id: &str,
    ) -> Result<bool, ForgeError> {
        Ok(self.storage.release_artifact(artifact_id.as_str(), owner_kind, owner_id)?)
    }

    /// Recompute the digest of a stored object and compare it with its name.
    pub fn verify_object(&self, content_id: &str) -> Result<bool, ForgeError> {
        let path = self.object_path_for(content_id)?;
        let mut file = File::open(&path).map_err(|e| {
            ForgeError::InvalidInput(format!("artifact object missing ({}): {e}", path.display()))
        })?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = [0u8; COPY_BUFFER_BYTES];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(hasher.finalize().to_hex().as_str() == content_id.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;
    use serde_json::json;

    fn setup(max_bytes: u64) -> (PathBuf, Arc<Storage>, ArtifactStore) {
        let base = std::env::temp_dir().join(format!(
            "forge-artifacts-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let storage = Arc::new(Storage::open(base.join("forge.db")).unwrap());
        let store = ArtifactStore::new(&base, storage.clone()).with_max_bytes(max_bytes);
        (base, storage, store)
    }

    #[test]
    fn identical_bytes_deduplicate_and_roundtrip_ranges() {
        let (base, _storage, store) = setup(DEFAULT_MAX_ARTIFACT_BYTES);
        let a = store.put_bytes(b"hello artifact", ArtifactKind::Document, "text/plain", json!({"name":"a.txt"})).unwrap();
        let b = store.put_bytes(b"hello artifact", ArtifactKind::Document, "text/plain", json!({"name":"b.txt"})).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.content_id, b.content_id);
        assert!(a.content_id.len() == 64);
        assert!(store.has_object(&a.content_id));
        assert!(store.verify_object(&a.content_id).unwrap());
        assert_eq!(store.read(&a.id).unwrap(), b"hello artifact");
        assert_eq!(store.read_range(&a.id, 6, 8).unwrap(), b"artifact");
        assert_eq!(store.metadata(&a.id).unwrap().size_bytes, 14);

        let other_kind = store.put_bytes(b"hello artifact", ArtifactKind::Log, "text/plain", json!({})).unwrap();
        assert_ne!(a.id, other_kind.id);
        assert_eq!(a.content_id, other_kind.content_id);
        // staging must be empty after publication
        let staging = base.join("objects/staging");
        let leftovers: Vec<_> = std::fs::read_dir(&staging).unwrap().flatten().collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn oversized_input_is_rejected_without_leaving_staging_file() {
        let (base, _storage, store) = setup(4);
        let err = store
            .put_bytes(b"too large", ArtifactKind::Document, "text/plain", json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("exceeds maximum size"));
        let staging = base.join("objects/staging");
        let leftovers: Vec<_> = std::fs::read_dir(&staging).unwrap().flatten().collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn file_import_retain_and_release_are_tracked() {
        let (base, _storage, store) = setup(DEFAULT_MAX_ARTIFACT_BYTES);
        let src = base.join("input.txt");
        std::fs::write(&src, "file bytes").unwrap();
        let artifact = store
            .put_file(&src, ArtifactKind::Source, "text/plain", json!({"path":"input.txt"}))
            .unwrap();
        assert_eq!(store.read(&artifact.id).unwrap(), b"file bytes");
        store.retain(&artifact.id, "message", "msg-1").unwrap();
        store.retain(&artifact.id, "message", "msg-1").unwrap();
        assert_eq!(store.storage().artifact_reference_count(artifact.id.as_str()).unwrap(), 1);
        assert!(store.release(&artifact.id, "message", "msg-1").unwrap());
        assert_eq!(store.storage().artifact_reference_count(artifact.id.as_str()).unwrap(), 0);
        let _ = std::fs::remove_dir_all(base);
    }
}
