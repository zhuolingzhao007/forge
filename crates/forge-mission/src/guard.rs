//! W2 write-scope and lock guardrails (闸 1/3 baseline: scope + locked paths).
//! Path matching is intentionally small: `**` crosses directories, `*` and `?`
//! stay within one segment.

pub const DEFAULT_LOCKED: &[&str] = &[".git/**", ".agent/**"];

/// Normalizes a repo-relative path; rejects absolute paths and parent escapes.
pub fn normalize_rel(raw: &str) -> Result<String, String> {
    let path = raw.trim().replace('\\', "/");
    let path = path.trim_start_matches("./").trim_start_matches('/');
    if path.is_empty() {
        return Err("empty path".into());
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return Err(format!("path escapes workspace: {raw}")),
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err("empty path".into());
    }
    Ok(parts.join("/"))
}

fn match_segments(pat: &[&str], path: &[&str]) -> bool {
    if pat.is_empty() {
        return path.is_empty();
    }
    if pat[0] == "**" {
        // `**` consumes zero or more path segments.
        if match_segments(&pat[1..], path) {
            return true;
        }
        return !path.is_empty() && match_segments(pat, &path[1..]);
    }
    if path.is_empty() {
        return false;
    }
    segment_match(pat[0], path[0]) && match_segments(&pat[1..], &path[1..])
}

fn segment_match(pat: &str, seg: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let s: Vec<char> = seg.chars().collect();
    let mut dp = vec![vec![false; s.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 0..=p.len() {
        for j in 0..=s.len() {
            if !dp[i][j] {
                continue;
            }
            if i < p.len() && p[i] == '*' {
                dp[i + 1][j] = true;
                if j < s.len() {
                    dp[i][j + 1] = true;
                }
            } else if i < p.len() && j < s.len() && (p[i] == '?' || p[i] == s[j]) {
                dp[i + 1][j + 1] = true;
            }
        }
    }
    dp[p.len()][s.len()]
}

/// Matches a normalized relative path against one glob pattern.
pub fn glob_match(pattern: &str, raw_path: &str) -> bool {
    let Ok(path) = normalize_rel(raw_path) else {
        return false;
    };
    let pat = pattern.trim().trim_start_matches("./").trim_start_matches('/');
    let pat_parts: Vec<&str> = pat.split('/').filter(|s| !s.is_empty()).collect();
    let path_parts: Vec<&str> = path.split('/').collect();
    !pat_parts.is_empty() && match_segments(&pat_parts, &path_parts)
}

/// True when a path is covered by any write-scope pattern.
pub fn path_in_scope(path: &str, write_scope: &[String]) -> bool {
    if write_scope.is_empty() {
        return false;
    }
    match normalize_rel(path) {
        Ok(norm) => write_scope.iter().any(|pat| glob_match(pat, &norm)),
        Err(_) => false,
    }
}

/// True when a path hits any locked pattern (defaults + mission-provided).
pub fn is_locked(path: &str, extra_locked: &[String]) -> bool {
    if DEFAULT_LOCKED.iter().any(|pat| glob_match(pat, path)) {
        return true;
    }
    let extra: Vec<String> = extra_locked.to_vec();
    path_in_scope(path, &extra)
}

/// Validates submitted file changes against scope and locks.
/// `profile` narrows write permissions (e.g. redteam only writes `redteam/`).
pub fn check_changes(
    profile: &str,
    write_scope: &[String],
    changed_files: &[String],
    extra_locked: &[String],
) -> Result<(), String> {
    if changed_files.is_empty() {
        return Err("change set is empty".into());
    }
    for raw in changed_files {
        let path = normalize_rel(raw)?;
        if is_locked(&path, extra_locked) {
            return Err(format!("locked path: {path}"));
        }
        if !super::profiles::allows_write(profile, &path, write_scope) {
            return Err(format!("out of write scope: {path}"));
        }
    }
    Ok(())
}

/// True when two scope lists can touch the same file.
pub fn scopes_overlap(a: &[String], b: &[String]) -> bool {
    for pat_a in a {
        for pat_b in b {
            if patterns_overlap(pat_a, pat_b) {
                return true;
            }
        }
    }
    false
}

fn patterns_overlap(a: &str, b: &str) -> bool {
    let pa: Vec<&str> = a.trim().split('/').filter(|s| !s.is_empty()).collect();
    let pb: Vec<&str> = b.trim().split('/').filter(|s| !s.is_empty()).collect();
    let mut memo = std::collections::HashMap::new();
    overlap_segments(&pa, &pb, &mut memo)
}

fn overlap_segments(a: &[&str], b: &[&str], memo: &mut std::collections::HashMap<(usize, usize), bool>) -> bool {
    overlap_at(a, 0, b, 0, memo)
}

fn overlap_at(
    a: &[&str],
    ai: usize,
    b: &[&str],
    bi: usize,
    memo: &mut std::collections::HashMap<(usize, usize), bool>,
) -> bool {
    if let Some(hit) = memo.get(&(ai, bi)) {
        return *hit;
    }
    let result = if ai == a.len() && bi == b.len() {
        true
    } else if ai == a.len() || bi == b.len() {
        // A trailing `**` can match zero segments.
        let rest_glob = |x: &[&str], i: usize| x[i..].iter().all(|s| *s == "**");
        if ai == a.len() {
            rest_glob(b, bi)
        } else {
            rest_glob(a, ai)
        }
    } else if a[ai] == "**" && b[bi] == "**" {
        overlap_at(a, ai + 1, b, bi + 1, memo)
            || overlap_at(a, ai + 1, b, bi, memo)
            || overlap_at(a, ai, b, bi + 1, memo)
    } else if a[ai] == "**" {
        overlap_at(a, ai + 1, b, bi, memo) || overlap_at(a, ai, b, bi + 1, memo)
    } else if b[bi] == "**" {
        overlap_at(a, ai + 1, b, bi, memo) || overlap_at(a, ai, b, bi + 1, memo)
    } else if segment_patterns_intersect(a[ai], b[bi]) {
        overlap_at(a, ai + 1, b, bi + 1, memo)
    } else {
        false
    };
    memo.insert((ai, bi), result);
    result
}

fn segment_patterns_intersect(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let a_wild = a.contains('*') || a.contains('?');
    let b_wild = b.contains('*') || b.contains('?');
    match (a_wild, b_wild) {
        (false, false) => false,
        (false, true) => segment_match(b, a),
        (true, false) => segment_match(a, b),
        // Two glob segments are conservatively treated as intersecting.
        (true, true) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn glob_matching_handles_double_star_and_segments() {
        assert!(glob_match("src/**", "src/a/b.ts"));
        assert!(glob_match("src/**", "src/main.rs"));
        assert!(!glob_match("src/**", "srcx/main.rs"));
        assert!(glob_match("src/*.ts", "src/a.ts"));
        assert!(!glob_match("src/*.ts", "src/a/b.ts"));
        assert!(glob_match("**/*.ts", "a/b/c.ts"));
        assert!(glob_match("src/?.ts", "src/a.ts"));
        assert!(!glob_match("src/?.ts", "src/ab.ts"));
        assert!(glob_match("src/a.ts", "src/a.ts"));
        assert!(!glob_match("src/a.ts", "src/b.ts"));
    }

    #[test]
    fn paths_are_normalized_and_escapes_rejected() {
        assert_eq!(normalize_rel("./src/a.ts").unwrap(), "src/a.ts");
        assert_eq!(normalize_rel("/src//a.ts").unwrap(), "src/a.ts");
        assert!(normalize_rel("../etc/passwd").is_err());
        assert!(normalize_rel("src/../../x").is_err());
    }

    #[test]
    fn scope_and_locked_checks_reject_out_of_scope_and_locked() {
        let ws = scope(&["src/a/**", "tests/a.ts"]);
        assert!(path_in_scope("src/a/x.rs", &ws));
        assert!(!path_in_scope("src/b/x.rs", &ws));
        assert!(check_changes("worker", &ws, &scope(&["src/a/x.rs"]), &[]).is_ok());
        let escaped = check_changes("worker", &ws, &scope(&["../evil"]), &[]).unwrap_err();
        assert!(escaped.contains("escapes workspace"));
        let out = check_changes("worker", &ws, &scope(&["src/b/x.rs"]), &[]).unwrap_err();
        assert!(out.contains("out of write scope"));
        let locked = check_changes("worker", &scope(&[".git/**", "src/**"]), &scope(&[".git/config"]), &[]).unwrap_err();
        assert!(locked.contains("locked path"));
        assert!(check_changes("worker", &scope(&["src/**"]), &scope(&["src/secret.rs"]), &scope(&["src/secret.rs"])).is_err());
        assert!(check_changes("worker", &ws, &[], &[]).is_err());
    }

    #[test]
    fn scope_overlap_detection() {
        assert!(scopes_overlap(&scope(&["src/a/**"]), &scope(&["src/a/x.rs"])));
        assert!(scopes_overlap(&scope(&["src/**/*.ts"]), &scope(&["src/a/**"])));
        assert!(!scopes_overlap(&scope(&["src/a/**"]), &scope(&["src/b/**"])));
        assert!(!scopes_overlap(&scope(&["src/a/x.ts"]), &scope(&["src/a/y.ts"])));
        assert!(scopes_overlap(&scope(&["**"]), &scope(&["src/a/**"])));
    }
}


/// Verification-only tasks (or tasks whose objective explicitly says not to edit
/// files) may complete with an empty change set.
pub fn is_verification_only(card: &super::events::TaskCard) -> bool {
    if matches!(card.kind.as_str(), "verify" | "test" | "audit" | "review") {
        return true;
    }
    if ["不修改", "不要修改", "只读", "核验", "校验"]
        .iter()
        .any(|k| card.objective.contains(k))
    {
        return true;
    }
    if card.write_scope.is_empty() {
        let lower = card.objective.to_lowercase();
        return ["验证", "检查", "测试", "核对", "verify", "validate", "check", "audit", "read-only"]
            .iter()
            .any(|k| lower.contains(k));
    }
    false
}
