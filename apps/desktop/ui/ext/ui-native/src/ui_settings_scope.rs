//! Scope stage setting helpers for ui-settings.json.

use serde_json::Value;

pub(crate) fn valid_scope(v: &str) -> bool {
    matches!(v, "minimal" | "team" | "full")
}

pub(crate) fn scope_from_json(v: &Value) -> Option<String> {
    v.get("scope")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .filter(|s| valid_scope(s))
        .map(str::to_string)
}

pub(crate) fn write_scope(obj: &mut serde_json::Map<String, Value>, scope: Option<&str>) {
    if let Some(scope) = scope {
        obj.insert("scope".into(), Value::String(scope.to_string()));
    }
}

pub(crate) fn scope_json(scope: Option<&str>) -> String {
    scope
        .filter(|v| valid_scope(v))
        .unwrap_or("minimal")
        .to_string()
}
