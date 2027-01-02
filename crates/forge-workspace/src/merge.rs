//! A replayable file batch: the only way a Mission's results reach the user's directory.
//! The isolated workspace is only needed while its final bytes are pinned.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_artifacts::ObjectStore;
use forge_domain::{
    ArtifactRepository, ContentId, ForgeError, MergeFile, MergeVersion, MissionMerge,
    ProjectIndexStore, WorkspaceMerge,
};

pub struct MergeWorkspace {
    data_dir: PathBuf,
    objects: ObjectStore,
    projects: Arc<dyn ProjectIndexStore>,
}

impl MergeWorkspace {
    pub fn new<R>(data_dir: &Path, storage: Arc<R>) -> Self
    where
        R: ArtifactRepository + ProjectIndexStore + 'static,
    {
        let projects: Arc<dyn ProjectIndexStore> = storage.clone();
        let artifacts: Arc<dyn ArtifactRepository> = storage;
        Self {
            data_dir: data_dir.to_path_buf(),
            objects: ObjectStore::new(data_dir, artifacts).with_max_bytes(u64::MAX),
            projects,
        }
    }

    /// Pin what `source` holds for `files` as the change to make in `root`, whose
    /// contents must still match each file's previous version when applied.
    /// Keep the returned GC guard until the submitted attempt pins its file contents.
    pub fn prepare(
        &self,
        source: &Path,
        root: &Path,
        files: &[(String, Option<MergeVersion>)],
    ) -> Result<(WorkspaceMerge, File), ForgeError> {
        let guard = self.objects.hold_gc()?;
        let root_identity = root_identity(root)?;
        let mut batch = Vec::with_capacity(files.len());
        for (path, before) in files {
            let rel = normalize_rel(path)?;
            reject_symlinks(source, &rel)?;
            let file = source.join(&rel);
            let after = file_version(&file)?;
            if let Some(version) = after {
                if self.objects.put_blob_file(&file)? != version.content {
                    return Err(ForgeError::Other(format!(
                        "workspace changed during submission: {path}"
                    )));
                }
            }
            batch.push(MergeFile {
                path: path.clone(),
                before: *before,
                after,
            });
        }
        let merge = WorkspaceMerge {
            root: root.to_path_buf(),
            root_identity,
            files: batch,
        };
        Ok((merge, guard))
    }

    /// Keep the project lock through the final acceptance transaction so a concurrent
    /// attempt cannot observe the new files while their intent is still pending.
    pub fn apply<T>(
        &self,
        merge: &MissionMerge,
        check_owner: impl Fn() -> Result<(), String>,
        accept: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, ForgeError> {
        self.apply_with_progress(merge, check_owner, accept, |_| {})
    }

    /// Report installed paths even if ownership changes or a later file conflicts.
    pub fn apply_with_progress<T>(
        &self,
        merge: &MissionMerge,
        check_owner: impl Fn() -> Result<(), String>,
        accept: impl FnOnce() -> Result<T, String>,
        installed: impl FnMut(&str),
    ) -> Result<T, ForgeError> {
        let root = &merge.workspace.root;
        let project = self
            .projects
            .find_project_by_root(&root.to_string_lossy())?
            .ok_or_else(|| ForgeError::InvalidInput("merge project missing".into()))?;
        if project.id.as_str() != merge.project_id {
            return Err(ForgeError::InvalidInput("merge project mismatch".into()));
        }
        let lock = open_lock(merge_lock_path(&self.data_dir, root)?)?;
        lock.lock()?;
        let source = |version: MergeVersion, _: &Path| self.objects.object_path(&version.content);
        install(
            &merge.workspace,
            source,
            || check_owner().map_err(ForgeError::Other),
            true,
            installed,
        )?;
        accept().map_err(ForgeError::Other)
    }
}

/// Serializes write-backs into `root` against other missions snapshotting it.
pub(crate) fn merge_lock_path(data_dir: &Path, root: &Path) -> std::io::Result<PathBuf> {
    let dir = data_dir.join("merge");
    fs::create_dir_all(&dir)?;
    let hash = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
    Ok(dir.join(format!("{}.lock", &hash[..12])))
}

pub(crate) fn open_lock(path: PathBuf) -> std::io::Result<File> {
    File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
}

fn normalize_rel(raw: &str) -> Result<PathBuf, ForgeError> {
    let rel = Path::new(raw);
    if raw.trim() != raw
        || (cfg!(unix) && raw.contains('\\'))
        || rel.file_name().is_none()
        || rel.components().any(|segment| {
            !matches!(
                segment,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(ForgeError::InvalidInput(format!(
            "invalid relative path: {raw}"
        )));
    }
    Ok(rel
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect())
}

pub(crate) fn reject_symlinks(root: &Path, rel: &Path) -> Result<(), ForgeError> {
    let mut path = root.to_path_buf();
    for part in rel.components() {
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => {
                return Err(ForgeError::InvalidInput(format!(
                    "symlink in workspace path: {}",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

/// Content and permission bits of a regular file; `None` when absent.
pub fn file_version(path: &Path) -> Result<Option<MergeVersion>, ForgeError> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if !metadata.is_file() {
        return Err(ForgeError::InvalidInput(format!(
            "not a regular file: {}",
            path.display()
        )));
    }
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o777;
    #[cfg(not(unix))]
    let mode = if metadata.permissions().readonly() {
        0o444
    } else {
        0o644
    };
    let hash = blake3::Hasher::new()
        .update_reader(File::open(path)?)?
        .finalize();
    Ok(Some(MergeVersion {
        content: ContentId::from_raw(*hash.as_bytes()),
        mode,
    }))
}

fn root_identity(root: &Path) -> Result<Option<(u64, u64)>, ForgeError> {
    if !root.is_dir() || root.canonicalize()? != root {
        return Err(ForgeError::InvalidInput("workspace root moved".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = root.metadata()?;
        Ok(Some((metadata.dev(), metadata.ino())))
    }
    #[cfg(not(unix))]
    Ok(None)
}

fn checked_path(merge: &WorkspaceMerge, rel: &Path) -> Result<PathBuf, ForgeError> {
    if root_identity(&merge.root)? != merge.root_identity {
        return Err(ForgeError::InvalidInput("workspace root replaced".into()));
    }
    reject_symlinks(&merge.root, rel)?;
    Ok(merge.root.join(rel))
}

fn current(merge: &WorkspaceMerge, rel: &Path) -> Result<Option<MergeVersion>, ForgeError> {
    file_version(&checked_path(merge, rel)?)
}

fn same_entry(before: &fs::Metadata, after: &fs::Metadata) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != after.dev()
            || before.ino() != after.ino()
            || before.ctime() != after.ctime()
            || before.ctime_nsec() != after.ctime_nsec()
        {
            return Ok(false);
        }
    }
    Ok(after.is_file()
        && before.len() == after.len()
        && before.permissions() == after.permissions()
        && before.modified()? == after.modified()?)
}

fn conflict(file: &MergeFile) -> ForgeError {
    ForgeError::Other(format!("workspace changed during task: {}", file.path))
}

fn install(
    merge: &WorkspaceMerge,
    source: impl Fn(MergeVersion, &Path) -> PathBuf,
    check_owner: impl Fn() -> Result<(), ForgeError>,
    replay: bool,
    mut installed: impl FnMut(&str),
) -> Result<usize, ForgeError> {
    let mut targets = HashSet::new();
    let mut pending = Vec::new();
    for file in &merge.files {
        let rel = normalize_rel(&file.path)?;
        if !targets.insert(rel.clone()) {
            return Err(ForgeError::InvalidInput(format!(
                "duplicate merge path: {}",
                file.path
            )));
        }
        let actual = current(merge, &rel)?;
        if replay && actual == file.after {
            installed(&file.path);
            continue;
        }
        if actual != file.before {
            return Err(conflict(file));
        }
        if let Some(after) = file.after {
            let src = source(after, &rel);
            if after.mode > 0o777
                || src.is_symlink()
                || file_version(&src)?.map(|v| v.content) != Some(after.content)
            {
                return Err(ForgeError::InvalidInput(format!(
                    "missing or invalid merge content: {}",
                    file.path
                )));
            }
        }
        pending.push((file, rel));
    }
    for (file, rel) in &pending {
        check_owner()?;
        let dst = checked_path(merge, rel)?;
        let check_target = || {
            // An editor can replace the path while we hash an open file or wait for SQLite.
            let entry = file.before.map(|_| dst.symlink_metadata()).transpose()?;
            if current(merge, rel)? != file.before {
                return Err(conflict(file));
            }
            check_owner()?;
            let target = checked_path(merge, rel)?;
            if let Some(before) = entry {
                if !same_entry(&before, &target.symlink_metadata()?)? {
                    return Err(conflict(file));
                }
            }
            Ok(())
        };
        if let Some(after) = file.after {
            fs::create_dir_all(dst.parent().unwrap())?;
            let staged = dst.with_file_name(format!(".forge-{}", uuid::Uuid::new_v4()));
            let temp = File::options().write(true).create_new(true).open(&staged)?;
            let replace = || -> Result<(), ForgeError> {
                let mut input = File::open(source(after, rel))?;
                let mut output = temp;
                std::io::copy(&mut input, &mut output)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    output.set_permissions(fs::Permissions::from_mode(after.mode))?;
                }
                #[cfg(not(unix))]
                {
                    let mut permissions = output.metadata()?.permissions();
                    permissions.set_readonly(after.mode == 0o444);
                    output.set_permissions(permissions)?;
                }
                output.sync_all()?;
                drop(output);
                if file_version(&staged)? != Some(after) {
                    return Err(ForgeError::Other(format!(
                        "staged content mismatch: {}",
                        file.path
                    )));
                }
                check_target()?;
                if file.before.is_none() {
                    // A create must fail if another program just created the same path.
                    fs::hard_link(&staged, &dst)?;
                    installed(&file.path);
                    fs::remove_file(&staged)?;
                } else {
                    fs::rename(&staged, &dst)?;
                    installed(&file.path);
                }
                Ok(())
            };
            if let Err(error) = replace() {
                let _ = fs::remove_file(&staged);
                return Err(error);
            }
        } else if file.before.is_some() {
            check_target()?;
            fs::remove_file(&dst)?;
            installed(&file.path);
        } else {
            continue;
        }
        #[cfg(unix)]
        File::open(dst.parent().unwrap())?.sync_all()?;
    }
    for file in &merge.files {
        if current(merge, &normalize_rel(&file.path)?)? != file.after {
            return Err(conflict(file));
        }
    }
    Ok(pending.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn merge_rechecks_the_destination_after_ownership_validation() {
        let base = std::env::temp_dir().join(format!("forge-merge-{}", uuid::Uuid::new_v4()));
        let (project, worker) = (base.join("repo"), base.join("worker"));
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&worker).unwrap();
        let project = project.canonicalize().unwrap();
        let file = project.join("source");
        fs::write(&file, "original").unwrap();
        let before = file_version(&file).unwrap();
        fs::write(worker.join("source"), "worker").unwrap();
        let merge = WorkspaceMerge {
            root: project.clone(),
            root_identity: root_identity(&project).unwrap(),
            files: vec![MergeFile {
                path: "source".into(),
                before,
                after: file_version(&worker.join("source")).unwrap(),
            }],
        };
        let checks = Cell::new(0);
        let result = install(
            &merge,
            |_, rel| worker.join(rel),
            || {
                checks.set(checks.get() + 1);
                if checks.get() == 2 {
                    let saved = project.join("editor-save");
                    fs::write(&saved, "modified")?;
                    fs::rename(saved, &file)?;
                }
                Ok(())
            },
            false,
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"modified");
        assert_eq!(fs::read_dir(&project).unwrap().count(), 1);
        assert!(normalize_rel(" source").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(normalize_rel(r"a\b").is_err());
            fs::write(&file, "original").unwrap();
            let mode = fs::metadata(&file).unwrap().permissions().mode() ^ 0o100;
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert!(install(&merge, |_, rel| worker.join(rel), || Ok(()), false, |_| {}).is_err());
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode(), mode);
        }
        fs::remove_dir_all(base).unwrap();
    }
}
