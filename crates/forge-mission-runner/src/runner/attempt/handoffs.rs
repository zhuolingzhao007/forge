use std::path::Path;
use forge_mission::state::MissionState;

pub(super) fn record_changed_path(changed: &mut Vec<String>, raw: &str) {
    // Fold repeated separators and /./ without resolving .. or following symlinks.
    let path = Path::new(raw);
    let path = path.strip_prefix(".").unwrap_or(path);
    if !changed.iter().any(|seen| Path::new(seen) == path) {
        changed.push(path.to_string_lossy().into_owned());
    }
}

#[test]
fn writes_to_the_same_path_have_one_merge_entry() {
    let mut changed = Vec::new();
    for raw in ["./src/a", "src//a", "src/./a", "src/b", "src/../a"] {
        record_changed_path(&mut changed, raw);
    }
    assert_eq!(changed, ["src/a", "src/b", "src/../a"]);
}

pub(super) fn upstream_handoffs(state: &MissionState, depends_on: &[String]) -> String {
    if depends_on.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for dep in depends_on {
        if let Some(att) = state
            .attempts
            .iter()
            .rev()
            .find(|a| a.task_id.as_deref() == Some(dep.as_str()) && a.status == "accepted")
        {
            let files = if att.changed_files.is_empty() {
                "none".to_string()
            } else {
                att.changed_files.join(", ")
            };
            let sum = att.summary.trim();
            lines.push(format!("- [{dep}] changed: {files} — {sum}"));
        }
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n[Completed upstream dependencies]\n{}",
            lines.join("\n")
        )
    }
}
