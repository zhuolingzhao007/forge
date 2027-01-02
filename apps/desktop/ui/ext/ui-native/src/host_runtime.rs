//! Host service cache, runtime lifetime and packaged resource discovery.
use crate::{ui_settings::forge_pi_dir, ui_sync};
use forge_application::Forge;
use forge_runtime::{PiRuntime, RuntimeOptions};
use forge_tools::SessionToolRouter;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) fn forge_for(data_dir: &Path) -> Result<Arc<Forge>, String> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Forge>>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|e| e.to_string())?;
    if let Some(forge) = cache.get(data_dir) {
        return Ok(forge.clone());
    }
    // Keep an in-flight request on its original workspace registry when data dirs change.
    cache.retain(|_, forge| Arc::strong_count(forge) > 1);
    let forge = Arc::new(Forge::open(data_dir).map_err(|e| e.to_string())?);
    forge.storage.set_mission_notifier(ui_sync::mission_changed);
    forge.workspaces.set_notifier(ui_sync::project_changed);
    cache.insert(data_dir.to_path_buf(), forge.clone());
    Ok(forge)
}

pub(crate) fn tokio_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("forge tokio runtime")
    })
}

pub(crate) fn tool_router() -> &'static Arc<SessionToolRouter> {
    static ROUTER: OnceLock<Arc<SessionToolRouter>> = OnceLock::new();
    ROUTER.get_or_init(|| Arc::new(SessionToolRouter::new()))
}

pub(crate) async fn shared_runtime(data_dir: &Path) -> Result<Arc<PiRuntime>, String> {
    #[cfg(test)]
    if let Some(rt) = test_runtimes().lock().unwrap().get(data_dir).cloned() {
        return Ok(rt);
    }
    static RT: OnceLock<tokio::sync::Mutex<Option<(PathBuf, PathBuf, Arc<PiRuntime>)>>> =
        OnceLock::new();
    static RETIRED_RTS: OnceLock<std::sync::Mutex<Vec<Arc<PiRuntime>>>> = OnceLock::new();
    let lock = RT.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = lock.lock().await;
    let effective_runtime_dir = active_pi_runtime_dir(data_dir);
    if let Some((dir, rdir, rt)) = guard.as_ref() {
        if dir == data_dir && rdir == &effective_runtime_dir && rt.health().await.is_ok() {
            return Ok(rt.clone());
        }
    }
    if let Some((_, _, old_rt)) = guard.take() {
        RETIRED_RTS
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .push(old_rt);
    }
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: effective_runtime_dir.clone(),
            agent_dir: forge_pi_dir(data_dir),
            tool_handler: tool_router().clone(),
            stderr_prefix: "pi".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    runtime
        .initialize(env!("CARGO_PKG_VERSION"))
        .await
        .map_err(|e| e.to_string())?;
    *guard = Some((
        data_dir.to_path_buf(),
        effective_runtime_dir,
        runtime.clone(),
    ));
    Ok(runtime)
}

/// Pi runtime directory from the promoted Forge bundle (`pi_runtime_dist.path`), falling back
/// to the built-in runtime directory. New Pi sessions pick up bundle switches without killing old ones.
fn active_pi_runtime_dir(data_dir: &Path) -> PathBuf {
    if let Ok(forge) = Forge::open(data_dir) {
        if let Ok(Some(bundle)) = forge.evolution().active_forge_bundle() {
            if let Some(pi_root) = forge_application::bundle_pi_runtime_dir(&bundle.manifest) {
                return pi_root;
            }
        }
    }
    runtime_dir()
}

#[cfg(test)]
static TEST_RUNTIMES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<PiRuntime>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
fn test_runtimes() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<PiRuntime>>>
{
    &TEST_RUNTIMES
}

/// Test-only per-data_dir runtime override. Never touches FORGE_RUNTIME_DIR env or the
/// production shared runtime slot, so concurrent tests stay isolated.
#[cfg(test)]
pub(crate) struct TestRuntimeCleanup {
    data_dir: PathBuf,
}

#[cfg(test)]
impl Drop for TestRuntimeCleanup {
    fn drop(&mut self) {
        test_runtimes().lock().unwrap().remove(&self.data_dir);
    }
}

#[cfg(test)]
pub(crate) async fn install_test_runtime(
    data_dir: &Path,
    rt_dir: &Path,
) -> Result<TestRuntimeCleanup, String> {
    let runtime = Arc::new(
        PiRuntime::new(RuntimeOptions {
            runtime_dir: rt_dir.to_path_buf(),
            agent_dir: forge_pi_dir(data_dir),
            tool_handler: tool_router().clone(),
            stderr_prefix: "pi-test".into(),
        })
        .map_err(|e| e.to_string())?,
    );
    runtime
        .initialize(env!("CARGO_PKG_VERSION"))
        .await
        .map_err(|e| e.to_string())?;
    test_runtimes()
        .lock()
        .unwrap()
        .insert(data_dir.to_path_buf(), runtime);
    Ok(TestRuntimeCleanup {
        data_dir: data_dir.to_path_buf(),
    })
}

/// The repository root, from this crate's source folder (see `build.rs`).
pub(crate) fn crate_root() -> PathBuf {
    Path::new(env!("FORGE_UI_CRATE_DIR"))
        .join("../../../../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn runtime_dir() -> PathBuf {
    std::env::var_os("FORGE_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| exe_ancestor_dir("Resources/runtime/pi"))
        .or_else(|| exe_ancestor_dir("runtime/pi"))
        .unwrap_or_else(|| crate_root().join("runtime/pi"))
}

pub(crate) fn resources_dir() -> PathBuf {
    std::env::var_os("FORGE_RESOURCES_DIR")
        .map(PathBuf::from)
        .or_else(|| exe_ancestor_dir("Resources/resources"))
        .or_else(|| exe_ancestor_dir("resources"))
        .unwrap_or_else(|| crate_root().join("resources"))
}

/// Locate a directory shipped beside a packaged `.app` bundle (`runtime/pi`,
/// `resources`) or inside its `Contents/Resources` directory.
fn exe_ancestor_dir(rel: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    find_ancestor_dir(exe.parent()?, rel, 5)
}

pub(super) fn find_ancestor_dir(start: &Path, rel: &str, max_depth: usize) -> Option<PathBuf> {
    let mut current = start.to_path_buf();
    for _ in 0..max_depth {
        let candidate = current.join(rel);
        if candidate.is_dir() {
            return Some(candidate);
        }
        current = current.parent()?.to_path_buf();
    }
    None
}
