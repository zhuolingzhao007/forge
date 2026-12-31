//! Pure CodeMapBuildInput -> CodeMapResponse assembly.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use forge_codegraph::imports::{FileImport, ImportResolver};
use forge_codegraph::is_test_path;
use forge_protocol::graph::{
    CodeMapEdgeKind, CodeMapExternalRef, CodeMapNode, CodeMapNodeKind, CodeMapResponse,
    QueryMetadata,
};
use forge_protocol::project::{ProjectCommand, ProjectModule};

use super::graph_algo::{compute_layers_and_cycles, pair_set_to_edges, sort_edges};
use super::grouping::{
    l1_group_for_file, node_commands, non_root_module_dirs, root_label, view_group_for_file,
    GroupAccum,
};
use super::prompt_limits::{DEFAULT_L1_MAX_NODES, DEFAULT_L2_MAX_NODES, MAX_TOP_FILES};
use super::OTHER_NODE_ID;

#[derive(Debug, Clone)]
pub struct CodeMapBuildInput {
    pub metadata: QueryMetadata,
    pub files: Vec<String>,
    pub imports: Vec<FileImport>,
    /// Pre-resolved bridge links as `(src_file, dst_file)` pairs.
    pub bridge_links: Vec<(String, String)>,
    pub modules: Vec<ProjectModule>,
    pub commands: Vec<ProjectCommand>,
    /// Module/directory relative path (`"."` for root) -> `(summary, source)` where source is `"manifest"` or `"readme"`.
    pub summaries: BTreeMap<String, (String, String)>,
    /// Module/directory relative path -> package/crate name from manifest.
    pub package_names: BTreeMap<String, String>,
    pub scope: String,
    /// Maximum cards in the returned scope (0 = use default cap: 32 for L1 panorama, 160 for L2 drill-down).
    pub max_nodes: usize,
}

impl Default for CodeMapBuildInput {
    fn default() -> Self {
        Self {
            metadata: QueryMetadata {
                source_snapshot: None,
                graph_revision: 1,
                providers: vec!["local".into()],
                freshness: forge_protocol::graph::GraphFreshness::Current,
                incomplete_reasons: vec![],
            },
            files: Vec::new(),
            imports: Vec::new(),
            bridge_links: Vec::new(),
            modules: Vec::new(),
            commands: Vec::new(),
            summaries: BTreeMap::new(),
            package_names: BTreeMap::new(),
            scope: String::new(),
            max_nodes: 0,
        }
    }
}

fn resolver_packages(input: &CodeMapBuildInput) -> Vec<(String, String)> {
    let mut packages: Vec<(String, String)> = input
        .package_names
        .iter()
        .map(|(dir, name)| (name.clone(), dir.clone()))
        .collect();
    for m in &input.modules {
        if !packages.iter().any(|(name, _)| name == &m.name) {
            packages.push((m.name.clone(), m.path.clone()));
        }
    }
    packages
}

fn resolve_imports(
    input: &CodeMapBuildInput,
    scope: &str,
    resolver: &ImportResolver<'_>,
) -> (BTreeSet<(String, String)>, u64) {
    let mut distinct_pairs = BTreeSet::new();
    let mut unresolved = 0u64;
    for imp in &input.imports {
        if imp.spec.starts_with("bridge:") {
            continue;
        }
        let src_in_scope = if scope.is_empty() {
            true
        } else {
            imp.src_path.starts_with(&format!("{scope}/"))
        };
        match resolver.resolve(&imp.src_path, &imp.spec) {
            Some(dst) if dst != imp.src_path => {
                distinct_pairs.insert((imp.src_path.clone(), dst));
            }
            Some(_) => {}
            None => {
                if src_in_scope && resolver.is_internal(&imp.src_path, &imp.spec) {
                    unresolved += 1;
                }
            }
        }
    }
    (distinct_pairs, unresolved)
}

fn merge_overflow(
    groups: &mut BTreeMap<String, GroupAccum>,
    limit: usize,
    scope: &str,
    fan_in: &HashMap<&str, usize>,
) -> (bool, HashMap<String, String>) {
    let mut file_to_node = HashMap::new();
    if groups.len() <= limit {
        for group in groups.values() {
            for f in &group.files {
                file_to_node.insert(f.clone(), group.id.clone());
            }
        }
        return (false, file_to_node);
    }

    let metric = |g: &GroupAccum| -> usize {
        if scope.is_empty() {
            g.files.len()
        } else {
            g.files
                .iter()
                .map(|f| fan_in.get(f.as_str()).copied().unwrap_or(0))
                .sum()
        }
    };
    let mut ranked: Vec<GroupAccum> = groups.values().cloned().collect();
    ranked.sort_by(|a, b| {
        metric(b)
            .cmp(&metric(a))
            .then_with(|| b.files.len().cmp(&a.files.len()))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut survivors: BTreeMap<String, GroupAccum> = BTreeMap::new();
    let mut overflow_files = BTreeSet::new();
    for (idx, group) in ranked.into_iter().enumerate() {
        let target_id = if idx < limit - 1 {
            group.id.clone()
        } else {
            OTHER_NODE_ID.to_string()
        };
        for f in &group.files {
            file_to_node.insert(f.clone(), target_id.clone());
        }
        if idx < limit - 1 {
            survivors.insert(group.id.clone(), group);
        } else {
            overflow_files.extend(group.files);
        }
    }
    if !overflow_files.is_empty() {
        survivors.insert(
            OTHER_NODE_ID.to_string(),
            GroupAccum {
                id: OTHER_NODE_ID.to_string(),
                label: "other".to_string(),
                path: String::new(),
                kind: CodeMapNodeKind::Group,
                files: overflow_files,
            },
        );
    }
    *groups = survivors;
    (true, file_to_node)
}

struct AggregatedEdges {
    imports: BTreeMap<(String, String), BTreeSet<(String, String)>>,
    bridges: BTreeMap<(String, String), BTreeSet<(String, String)>>,
    external: BTreeMap<(String, String, String), BTreeSet<(String, String)>>,
}

fn aggregate_edges(
    input: &CodeMapBuildInput,
    pairs: &BTreeSet<(String, String)>,
    file_to_node: &HashMap<String, String>,
    non_root: &[&ProjectModule],
    root_label: &str,
) -> AggregatedEdges {
    let mut imports: BTreeMap<(String, String), BTreeSet<(String, String)>> = BTreeMap::new();
    let mut external: BTreeMap<(String, String, String), BTreeSet<(String, String)>> =
        BTreeMap::new();
    for (src_file, dst_file) in pairs {
        let src_node = file_to_node.get(src_file);
        let dst_node = file_to_node.get(dst_file);
        match (src_node, dst_node) {
            (Some(from_id), Some(to_id)) if from_id != to_id => {
                imports
                    .entry((from_id.clone(), to_id.clone()))
                    .or_default()
                    .insert((src_file.clone(), dst_file.clone()));
            }
            (Some(from_id), None) => {
                let (ext_id, ext_label, _, _) = l1_group_for_file(dst_file, non_root, root_label);
                external
                    .entry((from_id.clone(), ext_id, ext_label))
                    .or_default()
                    .insert((src_file.clone(), dst_file.clone()));
            }
            (None, Some(to_id)) => {
                let (ext_id, ext_label, _, _) = l1_group_for_file(src_file, non_root, root_label);
                external
                    .entry((to_id.clone(), ext_id, format!("in\0{ext_label}")))
                    .or_default()
                    .insert((src_file.clone(), dst_file.clone()));
            }
            _ => {}
        }
    }

    let mut bridges: BTreeMap<(String, String), BTreeSet<(String, String)>> = BTreeMap::new();
    for (src_file, dst_file) in &input.bridge_links {
        if src_file == dst_file {
            continue;
        }
        if let (Some(from_id), Some(to_id)) =
            (file_to_node.get(src_file), file_to_node.get(dst_file))
        {
            if from_id != to_id {
                bridges
                    .entry((from_id.clone(), to_id.clone()))
                    .or_default()
                    .insert((src_file.clone(), dst_file.clone()));
            }
        }
    }
    AggregatedEdges {
        imports,
        bridges,
        external,
    }
}

fn external_refs_for(
    node_id: &str,
    external: &BTreeMap<(String, String, String), BTreeSet<(String, String)>>,
) -> Vec<CodeMapExternalRef> {
    let mut refs: Vec<CodeMapExternalRef> = external
        .iter()
        .filter(|((owner, _, _), _)| owner == node_id)
        .map(|((_, ext_id, key_label), pairs)| {
            let (direction, label) = if let Some(rest) = key_label.strip_prefix("in\0") {
                ("in".to_string(), rest.to_string())
            } else {
                ("out".to_string(), key_label.clone())
            };
            CodeMapExternalRef {
                node_id: ext_id.clone(),
                label,
                direction,
                count: pairs.len().min(u32::MAX as usize) as u32,
            }
        })
        .collect();
    refs.sort_by(|a, b| {
        a.node_id
            .cmp(&b.node_id)
            .then_with(|| a.direction.cmp(&b.direction))
    });
    refs
}

/// Pure builder: deterministic output for identical inputs, no IO.
pub fn build_code_map(input: &CodeMapBuildInput) -> CodeMapResponse {
    let raw_scope = input.scope.trim_matches('/');
    let scope = if raw_scope == "." { "" } else { raw_scope };
    let files: Vec<String> = input
        .files
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let non_root = non_root_module_dirs(&input.modules);
    let root_label = root_label(&input.modules, &input.package_names);

    let mut groups: BTreeMap<String, GroupAccum> = BTreeMap::new();
    for file in &files {
        if let Some((id, label, kind, path)) =
            view_group_for_file(file, scope, &non_root, &input.modules, &root_label)
        {
            groups
                .entry(id.clone())
                .or_insert_with(|| GroupAccum {
                    id,
                    label,
                    path,
                    kind,
                    files: BTreeSet::new(),
                })
                .files
                .insert(file.clone());
        }
    }

    let packages = resolver_packages(input);
    let resolver = ImportResolver::new(&files, &packages);
    let (distinct_pairs, unresolved_imports) = resolve_imports(input, scope, &resolver);

    let mut fan_in: HashMap<&str, usize> = HashMap::new();
    for (_, dst) in &distinct_pairs {
        *fan_in.entry(dst.as_str()).or_insert(0) += 1;
    }

    let limit = if input.max_nodes > 0 {
        input.max_nodes
    } else if scope.is_empty() {
        DEFAULT_L1_MAX_NODES
    } else {
        DEFAULT_L2_MAX_NODES
    }
    .max(1);
    let (truncated, file_to_node) = merge_overflow(&mut groups, limit, scope, &fan_in);

    let agg = aggregate_edges(
        input,
        &distinct_pairs,
        &file_to_node,
        &non_root,
        &root_label,
    );

    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in groups.keys() {
        adj.insert(id.clone(), BTreeSet::new());
    }
    for (from, to) in agg.imports.keys().chain(agg.bridges.keys()) {
        if from != to {
            if let Some(set) = adj.get_mut(from) {
                set.insert(to.clone());
            }
        }
    }
    let (layers, cyclic) = compute_layers_and_cycles(&adj);

    let mut edges = pair_set_to_edges(&agg.imports, CodeMapEdgeKind::Import, &layers);
    edges.extend(pair_set_to_edges(
        &agg.bridges,
        CodeMapEdgeKind::Bridge,
        &layers,
    ));
    sort_edges(&mut edges);

    let mut nodes: Vec<CodeMapNode> = Vec::with_capacity(groups.len());
    for group in groups.values() {
        let mut sorted_files: Vec<String> = group.files.iter().cloned().collect();
        sorted_files.sort_by(|a, b| {
            let fa = fan_in.get(a.as_str()).copied().unwrap_or(0);
            let fb = fan_in.get(b.as_str()).copied().unwrap_or(0);
            fb.cmp(&fa).then_with(|| a.cmp(b))
        });
        let top_files: Vec<String> = if group.kind == CodeMapNodeKind::File {
            vec![group.path.clone()]
        } else {
            sorted_files.into_iter().take(MAX_TOP_FILES).collect()
        };
        let (summary, summary_source) = if group.kind != CodeMapNodeKind::File
            && !group.path.is_empty()
            && group.id != OTHER_NODE_ID
        {
            match input.summaries.get(&group.path) {
                Some((text, src)) => (Some(text.clone()), Some(src.clone())),
                None => (None, None),
            }
        } else {
            (None, None)
        };
        let file_count = group.files.len();
        let test_file_count = group.files.iter().filter(|f| is_test_path(f)).count();
        nodes.push(CodeMapNode {
            id: group.id.clone(),
            kind: group.kind,
            label: group.label.clone(),
            path: group.path.clone(),
            summary,
            summary_source,
            layer: layers.get(&group.id).copied().unwrap_or(0),
            file_count: file_count.min(u32::MAX as usize) as u32,
            test_file_count: test_file_count.min(u32::MAX as usize) as u32,
            cyclic: cyclic.get(&group.id).copied().unwrap_or(false),
            top_files,
            external_deps: external_refs_for(&group.id, &agg.external),
            commands: node_commands(group, &input.commands),
        });
    }
    nodes.sort_by(|a, b| {
        a.layer
            .cmp(&b.layer)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.id.cmp(&b.id))
    });

    CodeMapResponse {
        metadata: input.metadata.clone(),
        scope: scope.to_string(),
        nodes,
        edges,
        unresolved_imports,
        truncated,
    }
}
