//! Resolution of extracted import specs to workspace file paths and internal/external classification.

use std::collections::HashSet;

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..idx].to_string(),
        None => String::new(),
    }
}

fn normalize_rel(path: &str) -> Option<String> {
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }
    Some(stack.join("/"))
}

fn join_rel(base_dir: &str, rel: &str) -> Option<String> {
    if base_dir.is_empty() || base_dir == "." {
        normalize_rel(rel)
    } else {
        normalize_rel(&format!("{base_dir}/{rel}"))
    }
}

fn rust_module_dir(src_path: &str) -> String {
    let dir = parent_dir(src_path);
    let file_name = src_path.rsplit('/').next().unwrap_or(src_path);
    match file_name {
        "lib.rs" | "main.rs" | "mod.rs" => dir,
        other => {
            let stem = other.strip_suffix(".rs").unwrap_or(other);
            join_rel(&dir, stem).unwrap_or(dir)
        }
    }
}

fn dir_has_files(files: &[String], dir: &str) -> bool {
    let prefix = if dir.is_empty() || dir == "." {
        String::new()
    } else {
        format!("{}/", dir.trim_end_matches('/'))
    };
    files.iter().any(|f| f.starts_with(&prefix) && f.len() > prefix.len())
}

fn package_src_root(dir: &str, files: &[String]) -> String {
    let clean_dir = if dir == "." { "" } else { dir.trim_end_matches('/') };
    let candidate = if clean_dir.is_empty() {
        "src".to_string()
    } else {
        format!("{clean_dir}/src")
    };
    if dir_has_files(files, &candidate) {
        candidate
    } else {
        clean_dir.to_string()
    }
}

/// Reusable lookup context so resolving thousands of imports against one file list stays O(1) per candidate.
pub struct ImportResolver<'a> {
    files: &'a [String],
    set: HashSet<&'a str>,
    packages: Vec<(String, String)>,
}

impl<'a> ImportResolver<'a> {
    pub fn new(files: &'a [String], packages: &[(String, String)]) -> Self {
        let set: HashSet<&'a str> = files.iter().map(String::as_str).collect();
        let mut pkgs: Vec<(String, String)> = packages
            .iter()
            .map(|(name, dir)| {
                let clean_dir = if dir == "." {
                    String::new()
                } else {
                    dir.trim_end_matches('/').to_string()
                };
                (name.clone(), clean_dir)
            })
            .collect();
        pkgs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Self {
            files,
            set,
            packages: pkgs,
        }
    }

    fn in_files(&self, candidate: Option<String>) -> Option<String> {
        match candidate {
            Some(p) if self.set.contains(p.as_str()) => Some(p),
            _ => None,
        }
    }

    fn ts_candidate_paths(base: &str) -> Vec<String> {
        let mut out = vec![base.to_string()];
        for ext in [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".json"] {
            out.push(format!("{base}{ext}"));
        }
        for ext in [".ts", ".tsx", ".js", ".jsx"] {
            out.push(format!("{base}/index{ext}"));
        }
        out
    }

    fn first_ts_candidate(&self, base: &str) -> Option<String> {
        for cand in Self::ts_candidate_paths(base) {
            if let Some(hit) = self.in_files(Some(cand)) {
                return Some(hit);
            }
        }
        None
    }

    fn resolve_ts(&self, src_path: &str, spec: &str) -> Option<String> {
        if spec.starts_with("./") || spec.starts_with("../") || spec == "." || spec == ".." {
            let base = join_rel(&parent_dir(src_path), spec)?;
            return self.first_ts_candidate(&base);
        }
        let matched = self.packages.iter().find(|(name, _)| {
            spec == name.as_str()
                || (name.len() < spec.len()
                    && spec.as_bytes()[name.len()] == b'/'
                    && spec.starts_with(name.as_str()))
        });
        let (name, dir) = matched?;
        let subpath = &spec[name.len()..];
        let subpath = subpath.strip_prefix('/').unwrap_or(subpath);
        if subpath.is_empty() {
            for base_rel in [format!("{dir}/index"), format!("{dir}/src/index")] {
                let clean = base_rel.trim_start_matches('/');
                if let Some(hit) = self.first_ts_candidate(clean) {
                    return Some(hit);
                }
            }
            return None;
        }
        self.first_ts_candidate(&join_rel(dir, subpath)?)
    }

    fn resolve_rs_segments(&self, base_dir: &str, segs: &[&str]) -> Option<String> {
        let clean: Vec<&str> = segs
            .iter()
            .copied()
            .filter(|s| !s.is_empty() && *s != "self")
            .collect();
        for k in (1..=clean.len()).rev() {
            let joined = clean[..k].join("/");
            for cand in [
                join_rel(base_dir, &format!("{joined}.rs")),
                join_rel(base_dir, &format!("{joined}/mod.rs")),
            ] {
                if let Some(hit) = self.in_files(cand) {
                    return Some(hit);
                }
            }
        }
        None
    }

    fn resolve_rs_module_file(&self, base_dir: &str) -> Option<String> {
        for rel in ["lib.rs", "mod.rs", "main.rs"] {
            if let Some(hit) = self.in_files(join_rel(base_dir, rel)) {
                return Some(hit);
            }
        }
        None
    }

    fn enclosing_src_root(&self, src_path: &str) -> String {
        let mut best: Option<&str> = None;
        for (_, dir) in &self.packages {
            if dir.is_empty() {
                continue;
            }
            if src_path.starts_with(&format!("{dir}/"))
                && best.map_or(true, |cur| dir.len() > cur.len())
            {
                best = Some(dir.as_str());
            }
        }
        if let Some(dir) = best {
            return package_src_root(dir, self.files);
        }
        if src_path.starts_with("src/") {
            "src".to_string()
        } else {
            parent_dir(src_path)
        }
    }

    fn match_rust_crate(&self, first_seg: &str) -> Option<&str> {
        self.packages
            .iter()
            .find(|(name, _)| name == first_seg || name.replace('-', "_") == first_seg)
            .map(|(_, dir)| dir.as_str())
    }

    fn resolve_rs(&self, src_path: &str, rest: &str) -> Option<String> {
        if let Some(mod_name) = rest.strip_prefix("mod:") {
            let base = rust_module_dir(src_path);
            return self
                .in_files(join_rel(&base, &format!("{mod_name}.rs")))
                .or_else(|| self.in_files(join_rel(&base, &format!("{mod_name}/mod.rs"))));
        }
        if rest == "self" {
            return self.in_files(Some(src_path.to_string()));
        }
        if let Some(after) = rest.strip_prefix("self::") {
            let base = rust_module_dir(src_path);
            let segs: Vec<&str> = after.split("::").collect();
            return self.resolve_rs_segments(&base, &segs);
        }
        if rest == "super" || rest.starts_with("super::") {
            let segs: Vec<&str> = rest.split("::").collect();
            let mut level = 0usize;
            while level < segs.len() && segs[level] == "super" {
                level += 1;
            }
            let mut base = rust_module_dir(src_path);
            for _ in 0..level {
                base = parent_dir(&base);
            }
            if level == segs.len() {
                return self.resolve_rs_module_file(&base);
            }
            return self.resolve_rs_segments(&base, &segs[level..]);
        }
        if rest == "crate" || rest.starts_with("crate::") {
            let src_root = self.enclosing_src_root(src_path);
            if rest == "crate" {
                return self.resolve_rs_module_file(&src_root);
            }
            let after = rest.strip_prefix("crate::").unwrap_or("");
            let segs: Vec<&str> = after.split("::").collect();
            return self.resolve_rs_segments(&src_root, &segs);
        }
        let rest_clean = rest.strip_prefix("::").unwrap_or(rest);
        let mut parts = rest_clean.split("::");
        let first = parts.next().unwrap_or("");
        if first.is_empty() {
            return None;
        }
        let remaining: Vec<&str> = parts.collect();
        if let Some(pkg_dir) = self.match_rust_crate(first) {
            let src_root = package_src_root(pkg_dir, self.files);
            if remaining.is_empty() {
                return self.resolve_rs_module_file(&src_root);
            }
            return self.resolve_rs_segments(&src_root, &remaining);
        }
        None
    }

    fn py_candidates(base_dir: &str, dotted: &str) -> Vec<String> {
        let mut out = Vec::new();
        if dotted.is_empty() {
            if let Some(p) = join_rel(base_dir, "__init__.py") {
                out.push(p);
            }
            return out;
        }
        let rel = dotted.replace('.', "/");
        if let Some(p) = join_rel(base_dir, &format!("{rel}.py")) {
            out.push(p);
        }
        if let Some(p) = join_rel(base_dir, &format!("{rel}/__init__.py")) {
            out.push(p);
        }
        out
    }

    fn resolve_py(&self, src_path: &str, rest: &str) -> Option<String> {
        if rest.starts_with('.') {
            let dots = rest.chars().take_while(|c| *c == '.').count();
            let after = &rest[dots..];
            let mut base = parent_dir(src_path);
            for _ in 0..dots.saturating_sub(1) {
                base = parent_dir(&base);
            }
            for cand in Self::py_candidates(&base, after) {
                if let Some(hit) = self.in_files(Some(cand)) {
                    return Some(hit);
                }
            }
            return None;
        }
        let mut cands = Self::py_candidates("", rest);
        cands.append(&mut Self::py_candidates("src", rest));
        for cand in cands {
            if let Some(hit) = self.in_files(Some(cand)) {
                return Some(hit);
            }
        }
        None
    }

    fn resolve_go(&self, import_path: &str) -> Option<String> {
        let mut best: Option<(&str, &str, usize)> = None;
        for (name, dir) in &self.packages {
            if name.is_empty() {
                continue;
            }
            if import_path == name.as_str()
                || (import_path.starts_with(name.as_str())
                    && import_path.as_bytes().get(name.len()) == Some(&b'/'))
            {
                if best.map_or(true, |(_, _, len)| name.len() > len) {
                    best = Some((name.as_str(), dir.as_str(), name.len()));
                }
            }
        }
        let (name, dir, _) = best?;
        let sub = &import_path[name.len()..];
        let sub = sub.strip_prefix('/').unwrap_or(sub);
        let target_dir = join_rel(dir, sub).unwrap_or_else(|| sub.to_string());
        self.files
            .iter()
            .filter(|f| f.ends_with(".go") && !f.ends_with("_test.go") && parent_dir(f) == target_dir)
            .min()
            .cloned()
    }

    pub fn resolve(&self, src_path: &str, spec: &str) -> Option<String> {
        if let Some(rest) = spec.strip_prefix("ts:") {
            return self.resolve_ts(src_path, rest);
        }
        if let Some(rest) = spec.strip_prefix("rs:") {
            return self.resolve_rs(src_path, rest);
        }
        if let Some(rest) = spec.strip_prefix("py:") {
            return self.resolve_py(src_path, rest);
        }
        if let Some(rest) = spec.strip_prefix("go:") {
            return self.resolve_go(rest);
        }
        None
    }

    pub fn is_internal(&self, src_path: &str, spec: &str) -> bool {
        let _ = src_path;
        if let Some(rest) = spec.strip_prefix("ts:") {
            if rest.starts_with("./") || rest.starts_with("../") || rest == "." || rest == ".." {
                return true;
            }
            return self.packages.iter().any(|(name, _)| {
                rest == name.as_str()
                    || (rest.starts_with(name.as_str())
                        && rest.as_bytes().get(name.len()) == Some(&b'/'))
            });
        }
        if let Some(rest) = spec.strip_prefix("rs:") {
            if rest.starts_with("crate")
                || rest.starts_with("self")
                || rest.starts_with("super")
                || rest.starts_with("mod:")
            {
                return true;
            }
            let rest_clean = rest.strip_prefix("::").unwrap_or(rest);
            let first = rest_clean.split("::").next().unwrap_or("");
            return !first.is_empty() && self.match_rust_crate(first).is_some();
        }
        if let Some(rest) = spec.strip_prefix("py:") {
            return rest.starts_with('.');
        }
        if let Some(rest) = spec.strip_prefix("go:") {
            return self.packages.iter().any(|(name, _)| {
                !name.is_empty()
                    && (rest == name.as_str()
                        || (rest.starts_with(name.as_str())
                            && rest.as_bytes().get(name.len()) == Some(&b'/')))
            });
        }
        false
    }
}

/// Resolve one `spec` from `src_path` to an existing workspace file path in `files`.
pub fn resolve_import_spec(
    src_path: &str,
    spec: &str,
    files: &[String],
    packages: &[(String, String)],
) -> Option<String> {
    ImportResolver::new(files, packages).resolve(src_path, spec)
}

/// Whether an unresolved `spec` from `src_path` refers to an internal/relative target rather than an external dependency.
pub fn is_internal_spec(src_path: &str, spec: &str, packages: &[(String, String)]) -> bool {
    ImportResolver::new(&[], packages).is_internal(src_path, spec)
}
