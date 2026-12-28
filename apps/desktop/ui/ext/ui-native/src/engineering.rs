//! Shared request parsing for engineering routes.

use forge_application::Forge;
use serde_json::Value;
use std::path::PathBuf;

pub(crate) mod evolution;
pub(crate) mod fabric;
pub(crate) mod graph;
pub(crate) mod lab;

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn limit_param(params: &Value, default: usize, max: usize) -> usize {
    params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(default)
        .clamp(1, max)
}

fn resolve_workspace(forge: &Forge, params: &Value) -> Result<PathBuf, String> {
    let workspace = str_param(params, "workspace");
    if let Some(id) = str_param(params, "project_id") {
        let project = crate::project::resolve(forge, Some(id), workspace)?;
        return Ok(PathBuf::from(project.root));
    }
    let Some(workspace) = workspace else {
        let projects = forge.projects.list().map_err(|e| e.to_string())?;
        let project = projects.first().ok_or("no workspace or project selected")?;
        return crate::project::resolve(forge, Some(project.id.as_str()), None)
            .map(|p| PathBuf::from(p.root));
    };
    let path = std::fs::canonicalize(workspace)
        .map_err(|e| format!("workspace: {e}"))?;
    if !path.is_dir() {
        return Err("workspace is not a directory".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::{evolution, fabric, graph, lab};
    use serde_json::{json, Value};
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-ui-eng-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn engineering_routes_validate_params_and_return_json_shapes() {
        let dir = temp_dir("routes");
        let data = dir.join("data");
        let workspace = dir.join("ws");
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        std::fs::write(
            workspace.join("src/orders.ts"),
            "export function OrdersSheet() { return 1; }\n",
        )
        .unwrap();
        std::fs::write(
            workspace.join("src/screen.ts"),
            "import { OrdersSheet } from \"./orders\";\nexport function screen() { return OrdersSheet(); }\n",
        )
        .unwrap();
        std::fs::write(
            workspace.join("src/orders.test.ts"),
            "import { OrdersSheet } from \"./orders\";\nOrdersSheet();\n",
        )
        .unwrap();
        let symbols = vec!["OrdersSheet".to_string()];
        let out = graph::handle(
            "/graph/context",
            &json!({"workspace": workspace, "symbols": symbols, "depth": 1}),
            &data,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            parsed["context"]["results"][0]["symbol"]["name"],
            "OrdersSheet"
        );
        assert_eq!(
            parsed["context"]["results"][0]["consumers"][0]["path"],
            "src/screen.ts"
        );

        let search: Value = serde_json::from_str(
            &graph::handle(
                "/graph/search",
                &json!({"workspace": workspace, "query": "Orders"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(search["symbols"][0]["name"], "OrdersSheet");
        let all: Value = serde_json::from_str(
            &graph::handle(
                "/graph/search",
                &json!({"workspace": workspace, "query": ""}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(all["symbols"].as_array().unwrap().len() >= 2);

        let impact: Value = serde_json::from_str(
            &graph::handle(
                "/graph/impact",
                &json!({"workspace": workspace, "symbol": "OrdersSheet", "depth": 1}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(impact["report"]["symbol"]["name"], "OrdersSheet");
        assert!(impact["report"]["affected_files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "src/screen.ts" && f["distance"] == 1));
        assert!(impact["report"]["tests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.as_str() == Some("src/orders.test.ts")));
        assert!(graph::handle(
            "/graph/impact",
            &json!({"workspace": workspace, "symbol": "Missing"}),
            &data
        )
        .is_err());
        assert!(graph::handle(
            "/graph/search",
            &json!({"workspace": "/definitely/not/here"}),
            &data
        )
        .is_err());

        let opps: Value = serde_json::from_str(
            &evolution::handle("/evolution/opportunities", &json!({}), &data).unwrap(),
        )
        .unwrap();
        assert!(opps["opportunities"].is_array());
        let effectiveness: Value = serde_json::from_str(
            &evolution::handle("/evolution/effectiveness", &json!({}), &data).unwrap(),
        )
        .unwrap();
        assert!(effectiveness["rows"].is_array());
        let draft_inputs: Value = serde_json::from_str(
            &evolution::handle("/evolution/draft_inputs", &json!({}), &data).unwrap(),
        )
        .unwrap();
        assert!(draft_inputs["inputs"].is_array());
        assert!(evolution::handle(
            "/evolution/experiment/create",
            &json!({"proposal_id": "missing"}),
            &data
        )
        .is_err());

        let snapshots: Value =
            serde_json::from_str(&fabric::handle("/fabric/snapshots", &json!({}), &data).unwrap())
                .unwrap();
        assert!(snapshots["snapshots"].is_array());
        assert_eq!(
            evolution::handle("/evolution/code/unknown", &json!({}), &data).unwrap_err(),
            "unknown code evolution route: /evolution/code/unknown"
        );
        assert_eq!(
            graph::handle("/graph/search/extra", &json!({}), &data).unwrap_err(),
            "unknown engineering route: /graph/search/extra"
        );

        let releases: Value =
            serde_json::from_str(&lab::handle("/lab/releases", &json!({}), &data).unwrap())
                .unwrap();
        assert!(releases["bundles"].is_array());
        assert!(releases["active"].is_array());

        assert!(evolution::handle(
            "/evolution/promote",
            &json!({"proposal_id": "missing"}),
            &data
        )
        .is_err());
        assert!(lab::handle("/lab/promote", &json!({}), &data).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
