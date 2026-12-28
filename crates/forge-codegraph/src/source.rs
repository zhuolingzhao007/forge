//! File selection shared by project discovery, the fallback scanner and both graph views.
use super::*;
use std::fs;
use std::io::Read;
use std::path::Component;

pub fn excluded_path(path: &Path) -> bool {
    path.components().any(|component| {
        if matches!(component, Component::CurDir) {
            return false;
        }
        let Component::Normal(name) = component else {
            return true;
        };
        let Some(name) = name.to_str() else {
            return true;
        };
        SKIP_DIRS.contains(&name) || name == ".DS_Store" || name.starts_with("._")
    })
}

pub(crate) fn relative(path: &str) -> Result<String, ForgeError> {
    let path = path.replace('\\', "/");
    if path.is_empty()
        || path.contains('\0')
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        || Path::new(&path)
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(ForgeError::InvalidInput(format!(
            "invalid graph path: {path}"
        )));
    }
    Ok(path)
}

/// Check every component, including tracked files replaced by links after checkout.
fn regular_file(root: &Path, path: &Path) -> Result<Option<fs::Metadata>, ForgeError> {
    if excluded_path(path) {
        return Ok(None);
    }
    let mut full = root.to_path_buf();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        full.push(part);
        let metadata = match full.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        if parts.peek().is_none() {
            return Ok(metadata.is_file().then_some(metadata));
        }
        if !metadata.is_dir() {
            return Ok(None);
        }
    }
    Ok(None)
}

pub(crate) fn read_source(root: &Path, path: &str) -> Result<Option<String>, ForgeError> {
    let Some(metadata) = regular_file(root, Path::new(path))? else {
        return Ok(None);
    };
    if metadata.len() > MAX_FILE_BYTES {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(root.join(path))?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE_BYTES as usize || bytes.contains(&0) {
        return Ok(None);
    }
    Ok(String::from_utf8(bytes).ok())
}

pub fn workspace_files(root: &Path) -> Result<Vec<String>, ForgeError> {
    selected_files(root, &[])
}

pub(crate) fn read_files(root: &Path) -> Result<BTreeMap<String, String>, ForgeError> {
    let mut files = BTreeMap::new();
    for path in workspace_files(root)? {
        if language_for(Path::new(&path)).is_some() {
            if let Some(text) = read_source(root, &path)? {
                files.insert(path, text);
            }
        }
    }
    Ok(files)
}

pub(crate) fn content_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

pub(crate) fn fingerprint(hashes: &BTreeMap<String, String>) -> String {
    let mut hash = blake3::Hasher::new();
    for (path, digest) in hashes {
        hash.update(path.as_bytes())
            .update(&[0])
            .update(digest.as_bytes())
            .update(&[0]);
    }
    hash.finalize().to_hex().to_string()
}

/// Empty selection means a full recheck. Git emits names relative to the selected
/// directory, even for a project opened below the repository root.
pub(crate) fn selected_files(root: &Path, selection: &[String]) -> Result<Vec<String>, ForgeError> {
    let root = root.canonicalize()?;
    let is_git = root
        .ancestors()
        .any(|dir| dir.join(".git/HEAD").is_file() || dir.join(".git").is_file());
    let mut files = Vec::new();
    if is_git {
        let output = std::process::Command::new("git")
            .current_dir(&root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .args([
                "--literal-pathspecs",
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
            ])
            .args(selection)
            .output()?;
        if !output.status.success() {
            return Err(ForgeError::Command(format!(
                "git ls-files: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        for bytes in output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|bytes| !bytes.is_empty())
        {
            let Ok(path) = std::str::from_utf8(bytes) else {
                continue;
            };
            if regular_file(&root, Path::new(path))?.is_some() {
                files.push(path.to_owned());
            }
        }
    } else {
        let base = root.clone();
        let wanted: Vec<PathBuf> = selection.iter().map(PathBuf::from).collect();
        let walk = ignore::WalkBuilder::new(&root)
            .hidden(false)
            .parents(false)
            .git_global(false)
            .require_git(false)
            .follow_links(false)
            .filter_entry(move |entry| {
                let Ok(path) = entry.path().strip_prefix(&base) else {
                    return false;
                };
                !excluded_path(path)
                    && (wanted.is_empty()
                        || wanted
                            .iter()
                            .any(|target| path.starts_with(target) || target.starts_with(path)))
            })
            .build();
        for entry in walk {
            let entry = entry.map_err(|err| ForgeError::Other(format!("scan workspace: {err}")))?;
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            if let Some(path) = entry.path().strip_prefix(&root).ok().and_then(Path::to_str) {
                files.push(path.replace(std::path::MAIN_SEPARATOR, "/"));
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    Ok(files)
}

pub(crate) fn source_file(path: &str, text: &str) -> Option<SourceFile> {
    Some(SourceFile {
        path: path.to_owned(),
        lang: language_for(Path::new(path))?,
        lines: text.lines().map(str::to_owned).collect(),
    })
}

pub fn file_symbols(root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
    let path = relative(path)?;
    let selected = selected_files(root, std::slice::from_ref(&path))?;
    if selected.contains(&path) {
        if let Some(file) = read_source(root, &path)?.and_then(|text| source_file(&path, &text)) {
            return Ok(extract_symbols(&file));
        }
    }
    Err(ForgeError::InvalidInput(format!("file not found: {path}")))
}
