//! A long-lived chat or Mission follows provider switches and offline fallback.
use super::*;
use forge_codegraph::{
    GraphCapabilities, GraphContext, GraphContextRequest, GraphDescriptor, ImpactReport,
    QueryMetadata, SymbolInfo,
};

impl Workspace {
    pub(super) fn codegraph_enabled(&self) -> bool {
        forge_plugins::PluginRegistry::load(&self.data_dir).is_enabled("codegraph")
    }

    fn provider(&self) -> &dyn CodeGraphProvider {
        if !self.codegraph_enabled() {
            return &self.disabled;
        }
        match self.state.lock().unwrap().active_provider {
            ProjectProvider::Builtin => &self.graph,
            ProjectProvider::External => &self.external,
        }
    }

    fn checked(&self, root: &Path) -> Result<&dyn CodeGraphProvider, ForgeError> {
        let (id, phase) = {
            let state = self.state.lock().unwrap();
            (state.project_id.clone(), state.phase)
        };
        if phase == ProjectPhase::Unavailable
            || root != self.root
            || Path::new(&self.projects.project_for_workspace(&id)?.root) != self.root
        {
            return Err(ForgeError::InvalidInput(
                "项目目录已变化，请重新选择".into(),
            ));
        }
        Ok(self.provider())
    }
}

impl CodeGraphProvider for Workspace {
    fn descriptor(&self) -> GraphDescriptor {
        self.provider().descriptor()
    }
    fn capabilities(&self) -> GraphCapabilities {
        self.provider().capabilities()
    }
    fn metadata(&self) -> QueryMetadata {
        self.provider().metadata()
    }
    fn invalidate(&self, paths: &[String]) {
        self.provider().invalidate(paths);
    }
    fn workspace_files(&self, root: &Path) -> Result<Vec<String>, ForgeError> {
        self.checked(root)?.workspace_files(root)
    }
    fn workspace_generation(&self, root: &Path) -> Result<Option<u64>, ForgeError> {
        self.checked(root)?.workspace_generation(root)
    }
    fn search(
        &self,
        root: &Path,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.checked(root)?.search(root, query, limit)
    }
    fn context(
        &self,
        root: &Path,
        request: &GraphContextRequest,
    ) -> Result<GraphContext, ForgeError> {
        self.checked(root)?.context(root, request)
    }
    fn impact(&self, root: &Path, symbol: &str, depth: usize) -> Result<ImpactReport, ForgeError> {
        self.checked(root)?.impact(root, symbol, depth)
    }
    fn context_at(
        &self,
        root: &Path,
        request: &GraphContextRequest,
        location: &SymbolInfo,
    ) -> Result<GraphContext, ForgeError> {
        self.checked(root)?.context_at(root, request, location)
    }
    fn impact_at(
        &self,
        root: &Path,
        location: &SymbolInfo,
        depth: usize,
    ) -> Result<ImpactReport, ForgeError> {
        self.checked(root)?.impact_at(root, location, depth)
    }
    fn impacts_at(
        &self,
        root: &Path,
        locations: &[SymbolInfo],
        depth: usize,
    ) -> Result<Vec<ImpactReport>, ForgeError> {
        self.checked(root)?.impacts_at(root, locations, depth)
    }
    fn symbols_in_file(&self, root: &Path, path: &str) -> Result<Vec<SymbolInfo>, ForgeError> {
        self.checked(root)?.symbols_in_file(root, path)
    }
}
