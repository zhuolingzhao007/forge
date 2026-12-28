//! A replayable file batch. The slot is only needed while publishing its final bytes.
use super::{file_version, normalize_rel, open_lock, pool_dir, reject_symlinks, WorkspaceSlot};
use forge_artifacts::ObjectStore;
use forge_domain::ForgeError;
use forge_store::{MergeFile, MergeVersion, MissionMerge, Storage, WorkspaceMerge};
use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct MergeWorkspace {
    data_dir: PathBuf,
    objects: ObjectStore,
}

impl MergeWorkspace {
    pub fn new(data_dir: &Path, storage: Arc<Storage>) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            objects: ObjectStore::new(data_dir, storage).with_max_bytes(u64::MAX),
        }
    }

    /// Keep the returned GC guard until the submitted attempt pins its file contents.
    pub fn prepare(
        &self,
        slot: &WorkspaceSlot,
        paths: &[String],
    ) -> Result<(WorkspaceMerge, File), ForgeError> {
        let guard = self.objects.hold_gc()?;
        Ok((slot.capture(paths, Some(&self.objects))?, guard))
    }

    /// Keep the project lock through the final acceptance transaction so a concurrent
    /// slot cannot observe the new files while their intent is still pending.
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
            .objects
            .storage()
            .find_project_by_root(&root.to_string_lossy())?
            .ok_or_else(|| ForgeError::InvalidInput("merge project missing".into()))?;
        if project.id.as_str() != merge.project_id {
            return Err(ForgeError::InvalidInput("merge project mismatch".into()));
        }
        let dir = pool_dir(&self.data_dir.join("slots"), root);
        fs::create_dir_all(&dir)?;
        let lock = open_lock(dir.join("merge.lock"))?;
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

impl WorkspaceSlot {
    pub(super) fn capture(
        &self,
        paths: &[String],
        objects: Option<&ObjectStore>,
    ) -> Result<WorkspaceMerge, ForgeError> {
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let rel = normalize_rel(path)?;
            reject_symlinks(&self.path, &rel)?;
            let source = self.path.join(&rel);
            let after = file_version(&source)?;
            if let (Some(store), Some(version)) = (objects, after) {
                if store.put_blob_file(&source)? != version.content {
                    return Err(ForgeError::Other(format!(
                        "slot changed during submission: {path}"
                    )));
                }
            }
            files.push(MergeFile {
                path: path.clone(),
                before: self.baseline.get(&rel).copied(),
                after,
            });
        }
        Ok(WorkspaceMerge {
            root: self.project_root.clone(),
            root_identity: self.root_identity,
            files,
        })
    }
}

pub(super) fn root_identity(root: &Path) -> Result<Option<(u64, u64)>, ForgeError> {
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

pub(super) fn install(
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
