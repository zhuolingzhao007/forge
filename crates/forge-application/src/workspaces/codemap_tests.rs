use super::{build_code_map, CodeMapBuildInput, OTHER_NODE_ID};
use forge_codegraph::FileImport;
use forge_protocol::graph::{CodeMapEdgeKind, CodeMapNode, CodeMapNodeKind, CodeMapResponse};
use forge_protocol::project::{ProjectCommand, ProjectModule};
use std::collections::{BTreeSet, HashMap};

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn module(path: &str, name: &str) -> ProjectModule {
    ProjectModule {
        path: path.to_string(),
        name: name.to_string(),
        markers: vec![],
    }
}

fn imp(src_path: &str, spec: &str) -> FileImport {
    FileImport {
        src_path: src_path.to_string(),
        line: 1,
        spec: spec.to_string(),
    }
}

fn cmd(program: &str, args: &[&str], cwd: &str, available: bool) -> ProjectCommand {
    ProjectCommand {
        program: program.to_string(),
        args: strings(args),
        cwd: cwd.to_string(),
        source: "test".to_string(),
        available,
    }
}

fn node<'a>(resp: &'a CodeMapResponse, id: &str) -> &'a CodeMapNode {
    resp.nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap_or_else(|| panic!("missing node {id} in {:?}", resp.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()))
}

fn assert_sorted_and_layered(resp: &CodeMapResponse) {
    for w in resp.nodes.windows(2) {
        let a = &w[0];
        let b = &w[1];
        assert!((a.layer, &a.path, &a.id) <= (b.layer, &b.path, &b.id));
    }
    let layers: HashMap<&str, u32> = resp.nodes.iter().map(|n| (n.id.as_str(), n.layer)).collect();
    for e in &resp.edges {
        assert_ne!(e.from, e.to);
        let from_layer = layers[e.from.as_str()];
        let to_layer = layers[e.to.as_str()];
        assert!(from_layer < to_layer, "edge {e:?} violates layer order");
    }
}

#[test]
fn ac08_cycles_are_marked_per_scc_and_cross_scc_layers_strictly_increase() {
    let mut input = CodeMapBuildInput {
        files: strings(&[
            "m_a/a.ts",
            "m_b/b.ts",
            "m_same/x.ts",
            "m_same/y.ts",
            "m_base/z.ts",
        ]),
        modules: vec![
            module("m_a", "A"),
            module("m_b", "B"),
            module("m_same", "Same"),
            module("m_base", "Base"),
        ],
        imports: vec![
            imp("m_a/a.ts", "ts:../m_b/b"),
            imp("m_b/b.ts", "ts:../m_a/a"),
            imp("m_same/x.ts", "ts:./y"),
            imp("m_same/y.ts", "ts:./x"),
            imp("m_a/a.ts", "ts:../m_base/z"),
        ],
        ..Default::default()
    };
    input.scope = "/".to_string();
    let resp = build_code_map(&input);

    assert_eq!(resp.scope, "");
    assert_eq!(resp.metadata, input.metadata);
    assert!(node(&resp, "m_a").cyclic);
    assert!(node(&resp, "m_b").cyclic);
    assert!(!node(&resp, "m_same").cyclic);

    assert_sorted_and_layered(&resp);
    // Intra-SCC edges are omitted from edges; cross-SCC dependency edge IS present (positive control).
    assert!(resp
        .edges
        .iter()
        .all(|e| !((e.from == "m_a" && e.to == "m_b") || (e.from == "m_b" && e.to == "m_a"))));
    assert!(resp
        .edges
        .iter()
        .any(|e| e.from == "m_a" && e.to == "m_base" && e.kind == CodeMapEdgeKind::Import));
    assert!(node(&resp, "m_a").layer < node(&resp, "m_base").layer);
    assert!(resp.nodes.iter().all(|n| n.file_count >= 1));
}

#[test]
fn ac09_unresolved_imports_count_only_internal_and_l1_has_no_external_deps() {
    let input = CodeMapBuildInput {
        files: strings(&["m1/a.ts", "m1/b.ts", "m2/c.ts"]),
        modules: vec![module("m1", "M1"), module("m2", "M2")],
        imports: vec![imp("m1/a.ts", "ts:./missing"), imp("m1/a.ts", "ts:react")],
        ..Default::default()
    };
    let resp = build_code_map(&input);
    assert_eq!(resp.unresolved_imports, 1);
    assert_eq!(resp.nodes.len(), 2);
    assert!(resp.nodes.iter().all(|n| n.external_deps.is_empty()));
}

#[test]
fn ac09_l2_groups_files_external_deps_and_scope_normalization() {
    let input = CodeMapBuildInput {
        files: strings(&["m1/a.ts", "m1/sub/b.ts", "m2/c.ts"]),
        modules: vec![
            module("m1", "M1"),
            module("m1/sub", "Sub Name"),
            module("m2", "External Module"),
        ],
        imports: vec![
            imp("m1/a.ts", "ts:../m2/c"),
            imp("m2/c.ts", "ts:../m1/a"),
            imp("m1/a.ts", "ts:./sub/b"),
        ],
        scope: "m1/".to_string(),
        ..Default::default()
    };
    let resp = build_code_map(&input);
    assert_eq!(resp.scope, "m1");
    assert_sorted_and_layered(&resp);

    let file_node = node(&resp, "m1/a.ts");
    assert_eq!(file_node.kind, CodeMapNodeKind::File);
    assert_eq!(file_node.label, "a.ts");
    assert_eq!(file_node.top_files, strings(&["m1/a.ts"]));
    assert_eq!(file_node.summary, None);

    let sub = node(&resp, "m1/sub");
    assert_eq!(sub.kind, CodeMapNodeKind::Group);
    assert_eq!(sub.label, "Sub Name");
    assert_eq!(sub.file_count, 1);

    assert!(resp
        .edges
        .iter()
        .any(|e| e.from == "m1/a.ts" && e.to == "m1/sub"));
    assert!(file_node
        .external_deps
        .iter()
        .any(|d| d.node_id == "m2" && d.direction == "out" && d.count == 1));
    assert!(file_node
        .external_deps
        .iter()
        .any(|d| d.node_id == "m2" && d.direction == "in" && d.count == 1));
    assert!(resp
        .nodes
        .iter()
        .flat_map(|n| n.external_deps.iter())
        .all(|d| d.node_id != "m1/sub"));
}

#[test]
fn ac10_bridge_links_produce_bridge_edges_weights_and_layers() {
    let input = CodeMapBuildInput {
        files: strings(&["m1/a.ts", "m1/c.ts", "m2/b.rs"]),
        modules: vec![module("m1", "M1"), module("m2", "M2")],
        bridge_links: vec![
            ("m1/a.ts".into(), "m2/b.rs".into()),
            ("m1/c.ts".into(), "m2/b.rs".into()),
            ("m1/a.ts".into(), "m2/b.rs".into()),
            ("m1/a.ts".into(), "m1/c.ts".into()),
        ],
        ..Default::default()
    };
    let resp = build_code_map(&input);
    assert_sorted_and_layered(&resp);
    let edge = resp
        .edges
        .iter()
        .find(|e| e.from == "m1" && e.to == "m2" && e.kind == CodeMapEdgeKind::Bridge)
        .expect("expected m1 -> m2 bridge edge");
    assert_eq!(edge.weight, 2);
    assert!(resp.edges.iter().all(|e| e.from != e.to));
    assert!(node(&resp, "m1").layer < node(&resp, "m2").layer);
}

#[test]
fn ac11_l1_node_cap_merges_overflow_into_other_and_truncates() {
    let mut files = Vec::new();
    let counts = [("m1", 4), ("m2", 3), ("m3", 2), ("m4", 1), ("m5", 1)];
    let mut modules = Vec::new();
    for (m, count) in counts {
        modules.push(module(m, m));
        for i in 0..count {
            files.push(format!("{m}/f{i}.ts"));
        }
    }
    let input = CodeMapBuildInput {
        files,
        modules,
        max_nodes: 3,
        ..Default::default()
    };
    let resp = build_code_map(&input);
    assert!(resp.truncated);
    assert_eq!(resp.nodes.len(), 3);
    let ids: BTreeSet<&str> = resp.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains("m1") && ids.contains("m2"));
    assert!(!ids.contains("m3") && !ids.contains("m5"));
    assert!(ids.contains(OTHER_NODE_ID));

    let other = node(&resp, OTHER_NODE_ID);
    assert_eq!(other.kind, CodeMapNodeKind::Group);
    assert_eq!(other.path, "");
    assert_eq!(other.label, "other");
    assert_eq!(other.summary, None);
    assert_eq!(other.summary_source, None);
    assert!(other.commands.is_empty());

    // Default cap (0) uses 32 for L1; a cap above group count does not truncate.
    let many_files: Vec<String> = (0..40).map(|i| format!("mod{i:02}/f.ts")).collect();
    let many_modules: Vec<ProjectModule> = (0..40).map(|i| module(&format!("mod{i:02}"), "m")).collect();
    let default_cap = build_code_map(&CodeMapBuildInput {
        files: many_files,
        modules: many_modules,
        max_nodes: 0,
        ..Default::default()
    });
    assert_eq!(default_cap.nodes.len(), 32);
    assert!(default_cap.truncated);

    let untruncated = build_code_map(&CodeMapBuildInput {
        max_nodes: 10,
        ..input
    });
    assert!(!untruncated.truncated);
    assert_eq!(untruncated.nodes.len(), 5);
    assert!(!untruncated.nodes.iter().any(|n| n.id == OTHER_NODE_ID));
}

#[test]
fn ac11_l2_node_cap_respects_custom_limit() {
    let mut files = Vec::new();
    for seg in ["a", "b", "c", "d"] {
        files.push(format!("pkg/{seg}/one.ts"));
        files.push(format!("pkg/{seg}/two.ts"));
    }
    let resp = build_code_map(&CodeMapBuildInput {
        files,
        scope: "/pkg/".to_string(),
        max_nodes: 3,
        ..Default::default()
    });
    assert_eq!(resp.scope, "pkg");
    assert!(resp.truncated);
    assert_eq!(resp.nodes.len(), 3);
    assert!(resp.nodes.iter().any(|n| n.id == OTHER_NODE_ID));
    assert!(resp.nodes.iter().filter(|n| n.id != OTHER_NODE_ID).count() == 2);
}

#[test]
fn ac11_l1_root_node_and_longest_module_prefix_grouping() {
    let input = CodeMapBuildInput {
        files: strings(&["root.ts", "src/a.ts", "src/sub/b.ts"]),
        modules: vec![module(".", "Workspace"), module("src", "Src"), module("src/sub", "SubPkg")],
        package_names: [(".".to_string(), "ignored".to_string())]
            .into_iter()
            .collect(),
        ..Default::default()
    };
    let resp = build_code_map(&input);
    assert_eq!(node(&resp, ".").kind, CodeMapNodeKind::Module);
    assert_eq!(node(&resp, ".").label, "Workspace");
    assert_eq!(node(&resp, ".").file_count, 1);
    assert_eq!(node(&resp, "src").file_count, 1);
    assert_eq!(node(&resp, "src/sub").label, "SubPkg");
    assert_eq!(node(&resp, "src/sub").file_count, 1);
}

#[test]
fn ac02_module_summaries_metadata_and_commands_follow_contract() {
    let mut summaries = std::collections::BTreeMap::new();
    summaries.insert("pkg/a".to_string(), ("Manifest summary".to_string(), "manifest".to_string()));
    summaries.insert("pkg/a/x.rs".to_string(), ("File summary".to_string(), "readme".to_string()));
    let mut input = CodeMapBuildInput {
        files: strings(&["root.rs", "pkg/a/x.rs", "pkg/b/z.rs", "tsmod/y.ts"]),
        modules: vec![
            module(".", "Root"),
            module("pkg/a", "A"),
            module("pkg/b", "B"),
            module("tsmod", "TS"),
        ],
        commands: vec![
            cmd("cargo", &["sub"], "pkg/a/sub", false),
            cmd("cargo", &["exact1"], "pkg/a", true),
            cmd("cargo", &["exact2"], "/pkg/a/", true),
            cmd("cargo", &["root"], ".", true),
            cmd("npm", &["test"], "", true),
        ],
        summaries,
        scope: "pkg/a".to_string(),
        ..Default::default()
    };
    input.metadata.graph_revision = 77;
    let l2 = build_code_map(&input);
    assert_eq!(l2.metadata.graph_revision, 77);
    let fnode = node(&l2, "pkg/a/x.rs");
    assert_eq!(fnode.kind, CodeMapNodeKind::File);
    assert!(fnode.commands.is_empty());
    assert_eq!(fnode.summary, None);

    let l1 = build_code_map(&CodeMapBuildInput {
        scope: String::new(),
        ..input
    });
    let a = node(&l1, "pkg/a");
    assert_eq!(a.summary.as_deref(), Some("Manifest summary"));
    assert_eq!(a.summary_source.as_deref(), Some("manifest"));
    assert_eq!(
        a.commands.iter().map(|c| c.args[0].as_str()).collect::<Vec<_>>(),
        vec!["exact1", "exact2", "sub"]
    );
    assert!(!a.commands[2].available);

    let b = node(&l1, "pkg/b");
    assert_eq!(b.commands.len(), 1);
    assert_eq!(b.commands[0].args, strings(&["root"]));
    assert_eq!(b.summary, None);

    let ts = node(&l1, "tsmod");
    assert_eq!(ts.commands.len(), 1);
    assert_eq!(ts.commands[0].program, "npm");

    let root = node(&l1, ".");
    assert_eq!(
        root.commands.iter().map(|c| c.program.as_str()).collect::<Vec<_>>(),
        vec!["cargo", "npm"]
    );
}

#[test]
fn ac12_top_files_rank_by_distinct_other_src_fan_in_tiebreak_and_cap_five() {
    let mut files: Vec<String> = (0..6).map(|i| format!("m1/f{i}.ts")).collect();
    files.extend(strings(&["m2/o1.ts", "m2/o2.ts"]));
    let input = CodeMapBuildInput {
        files,
        modules: vec![module("m1", "M1"), module("m2", "M2")],
        imports: vec![
            imp("m2/o1.ts", "ts:../m1/f3"),
            imp("m2/o2.ts", "ts:../m1/f3"),
            imp("m2/o1.ts", "ts:../m1/f1"),
            imp("m2/o2.ts", "ts:../m1/f0"),
            imp("m1/f0.ts", "ts:./f0"),
        ],
        ..Default::default()
    };
    let resp = build_code_map(&input);
    let m1 = node(&resp, "m1");
    assert_eq!(m1.file_count, 6);
    assert_eq!(
        m1.top_files,
        strings(&["m1/f3.ts", "m1/f0.ts", "m1/f1.ts", "m1/f2.ts", "m1/f4.ts"])
    );
    let edge = resp
        .edges
        .iter()
        .find(|e| e.from == "m2" && e.to == "m1")
        .expect("expected import edge m2 -> m1");
    assert_eq!(edge.weight, 4);
}
