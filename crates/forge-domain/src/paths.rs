pub fn path_matches(pattern: &str, path: &str) -> bool {
    globset::GlobBuilder::new(pattern)
        .literal_separator(false)
        .build()
        .map(|glob| glob.compile_matcher().is_match(path))
        .unwrap_or(false)
}

fn literal_prefix(pattern: &str) -> &str {
    match pattern.find(['*', '?', '[', '{']) {
        Some(idx) => &pattern[..idx],
        None => pattern,
    }
}

pub fn patterns_overlap(a: &str, b: &str) -> bool {
    let pa = literal_prefix(a).trim_end_matches('/');
    let pb = literal_prefix(b).trim_end_matches('/');
    if pa.is_empty() || pb.is_empty() {
        return true;
    }
    pa == pb || pa.starts_with(&format!("{pb}/")) || pb.starts_with(&format!("{pa}/"))
}
