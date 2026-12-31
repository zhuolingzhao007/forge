use super::{
    bridge_links_from_sources, extract_imports_from_text, is_internal_spec, resolve_import_spec,
};
use std::collections::BTreeSet;

fn line_specs(path: &str, text: &str) -> Vec<(u32, String)> {
    let out = extract_imports_from_text(path, text);
    assert!(out.iter().all(|i| i.src_path == path));
    assert!(out.iter().all(|i| !i.spec.starts_with("bridge:")));
    out.into_iter().map(|i| (i.line, i.spec)).collect()
}

fn files(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn packages(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(n, d)| (n.to_string(), d.to_string()))
        .collect()
}

#[test]
fn ac09_extracts_rust_imports_sorted_deduped_and_ignores_comments() {
    let text = concat!(
        "// use crate::ignored;\n",
        "use crate::a::b;\n",
        "pub use self::x as y;\n",
        "use crate::a::{b, c};\n",
        "use crate::a::{self, b};\n",
        "mod foo;\n",
        "use crate::z::{\n",
        "    q,\n",
        "};\n",
        "use crate::dup::{b, b};\n",
    );
    let got = line_specs("src/lib.rs", text);
    let expected = vec![
        (2, "rs:crate::a::b".into()),
        (3, "rs:self::x".into()),
        (4, "rs:crate::a::b".into()),
        (4, "rs:crate::a::c".into()),
        (5, "rs:crate::a".into()),
        (5, "rs:crate::a::b".into()),
        (6, "rs:mod:foo".into()),
        (7, "rs:crate::z::q".into()),
        (10, "rs:crate::dup::b".into()),
    ];
    assert_eq!(got, expected);
}

#[test]
fn ac09_extracts_ts_python_and_go_imports() {
    let ts = concat!(
        "// import './ignored';\n",
        "import { x } from \"./x\";\n",
        "import './side';\n",
        "export * from \"../mod\";\n",
        "const a = require(\"./r\");\n",
        "const b = import(\"./dyn\");\n",
    );
    assert_eq!(
        line_specs("src/app.ts", ts),
        vec![
            (2, "ts:./x".into()),
            (3, "ts:./side".into()),
            (4, "ts:../mod".into()),
            (5, "ts:./r".into()),
            (6, "ts:./dyn".into()),
        ]
    );

    let py = concat!(
        "# import nope\n",
        "import a.b\n",
        "import a, b\n",
        "from a.b import c, d\n",
        "from . import x\n",
        "from .pkg import x\n",
    );
    assert_eq!(
        line_specs("pkg/mod.py", py),
        vec![
            (2, "py:a.b".into()),
            (3, "py:a".into()),
            (3, "py:b".into()),
            (4, "py:a.b".into()),
            (4, "py:a.b.c".into()),
            (4, "py:a.b.d".into()),
            (5, "py:.".into()),
            (5, "py:.x".into()),
            (6, "py:.pkg".into()),
            (6, "py:.pkg.x".into()),
        ]
    );

    let go = concat!(
        "// import \"ignored.example/x\"\n",
        "import \"example.com/m/p\"\n",
        "import (\n",
        "    \"example.com/m/q\"\n",
        "    alias \"example.com/m/r\"\n",
        ")\n",
    );
    assert_eq!(
        line_specs("cmd/main.go", go),
        vec![
            (2, "go:example.com/m/p".into()),
            (4, "go:example.com/m/q".into()),
            (5, "go:example.com/m/r".into()),
        ]
    );
}

#[test]
fn ac09_resolves_ts_and_rust_workspace_imports_to_exact_files() {
    let fs = files(&[
        "web/src/x.ts",
        "web/src/mod/index.ts",
        "packages/ui/src/index.ts",
        "crates/app/src/a/b.rs",
        "crates/app/src/mdir/mod.rs",
        "crates/app/src/mdir/child.rs",
        "crates/store/src/lib.rs",
        "crates/store/src/db.rs",
    ]);
    let pkgs = packages(&[
        ("forge-app", "crates/app"),
        ("forge-store", "crates/store"),
        ("@scope/ui", "packages/ui"),
    ]);

    let ts_src = "web/src/app.ts";
    assert_eq!(
        resolve_import_spec(ts_src, "ts:./x", &fs, &pkgs).as_deref(),
        Some("web/src/x.ts")
    );
    assert_eq!(
        resolve_import_spec(ts_src, "ts:./mod", &fs, &pkgs).as_deref(),
        Some("web/src/mod/index.ts")
    );
    assert_eq!(
        resolve_import_spec(ts_src, "ts:../src/x", &fs, &pkgs).as_deref(),
        Some("web/src/x.ts")
    );
    assert_eq!(
        resolve_import_spec(ts_src, "ts:@scope/ui", &fs, &pkgs).as_deref(),
        Some("packages/ui/src/index.ts")
    );
    assert_eq!(resolve_import_spec(ts_src, "ts:react", &fs, &pkgs), None);

    let rs_src = "crates/app/src/mdir/mod.rs";
    assert_eq!(
        resolve_import_spec(rs_src, "rs:crate::a::b", &fs, &pkgs).as_deref(),
        Some("crates/app/src/a/b.rs")
    );
    // Trailing non-module segments (e.g. a type name) trim progressively down to the module file.
    assert_eq!(
        resolve_import_spec(rs_src, "rs:crate::a::b::Item", &fs, &pkgs).as_deref(),
        Some("crates/app/src/a/b.rs")
    );
    assert_eq!(
        resolve_import_spec(rs_src, "rs:self::child", &fs, &pkgs).as_deref(),
        Some("crates/app/src/mdir/child.rs")
    );
    assert_eq!(
        resolve_import_spec(rs_src, "rs:super::a::b", &fs, &pkgs).as_deref(),
        Some("crates/app/src/a/b.rs")
    );
    assert_eq!(
        resolve_import_spec(rs_src, "rs:mod:child", &fs, &pkgs).as_deref(),
        Some("crates/app/src/mdir/child.rs")
    );
    assert_eq!(
        resolve_import_spec(rs_src, "rs:forge_store::db", &fs, &pkgs).as_deref(),
        Some("crates/store/src/db.rs")
    );
    assert_eq!(
        resolve_import_spec(rs_src, "rs:forge_store", &fs, &pkgs).as_deref(),
        Some("crates/store/src/lib.rs")
    );
}

#[test]
fn ac09_distinguishes_external_from_unresolved_internal_specs() {
    let fs = files(&[
        "pkg/sub/__init__.py",
        "pkg/sub/x.py",
        "pkg/other.py",
        "src/top.py",
    ]);
    let pkgs = packages(&[]);

    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:.x", &fs, &pkgs).as_deref(),
        Some("pkg/sub/x.py")
    );
    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:.", &fs, &pkgs).as_deref(),
        Some("pkg/sub/__init__.py")
    );
    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:..other", &fs, &pkgs).as_deref(),
        Some("pkg/other.py")
    );
    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:top", &fs, &pkgs).as_deref(),
        Some("src/top.py")
    );

    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:missing.abs", &fs, &pkgs),
        None
    );
    assert!(!is_internal_spec("pkg/sub/mod.py", "py:missing.abs", &pkgs));
    assert_eq!(
        resolve_import_spec("pkg/sub/mod.py", "py:.missing", &fs, &pkgs),
        None
    );
    assert!(is_internal_spec("pkg/sub/mod.py", "py:.missing", &pkgs));

    let rs_src = "crates/app/src/mdir/mod.rs";
    for spec in [
        "rs:crate::missing::Thing",
        "rs:self::nope",
        "rs:super::nope",
    ] {
        assert_eq!(resolve_import_spec(rs_src, spec, &fs, &pkgs), None);
        assert!(
            is_internal_spec(rs_src, spec, &pkgs),
            "{spec} should be internal"
        );
    }
    for spec in ["rs:std::collections::HashMap", "rs:serde::Serialize"] {
        assert_eq!(resolve_import_spec(rs_src, spec, &fs, &pkgs), None);
        assert!(!is_internal_spec(rs_src, spec, &pkgs), "{spec} is external");
    }
}

#[test]
fn ac09_resolves_go_package_dirs_to_first_non_test_go_file() {
    let fs = files(&[
        "pkg/sub/a_test.go",
        "pkg/sub/b.go",
        "pkg/sub/deep/nested.go",
        "main.go",
    ]);
    let pkgs = packages(&[("example.com/m", "pkg"), ("example.com/root", "")]);

    assert_eq!(
        resolve_import_spec("pkg/main.go", "go:example.com/m/sub", &fs, &pkgs).as_deref(),
        Some("pkg/sub/b.go")
    );
    assert_eq!(
        resolve_import_spec("cmd/main.go", "go:example.com/root", &fs, &pkgs).as_deref(),
        Some("main.go")
    );
    assert_eq!(
        resolve_import_spec("pkg/main.go", "go:example.com/m/missing", &fs, &pkgs),
        None
    );
    assert!(is_internal_spec(
        "pkg/main.go",
        "go:example.com/m/missing",
        &pkgs
    ));
    assert_eq!(
        resolve_import_spec("pkg/main.go", "go:external.example/lib", &fs, &pkgs),
        None
    );
    assert!(!is_internal_spec(
        "pkg/main.go",
        "go:external.example/lib",
        &pkgs
    ));
}

#[test]
fn ac10_bridge_links_match_routes_longest_literal_tiebreak_and_skip_tests() {
    let ts = vec![
        (
            "web/src/api.ts".to_string(),
            concat!(
                "api(\"/graph/search\")\n",
                "api ('/api/v1/users')\n",
                "\"/graph/context\": handler,\n",
                "api(\"/after/test\")\n",
                "api(\"/\")\n",
                "api(\"/tie\")\n",
                "api(\"/graph/search\")\n",
            )
            .to_string(),
        ),
        (
            "web/src/other.ts".to_string(),
            "api(\"/graph/search\")".to_string(),
        ),
    ];
    let rs = vec![
        (
            "native/src/routes.rs".to_string(),
            "fn r() {\n let a = \"/graph/search\";\n let b = \"/api/\";\n}\n".to_string(),
        ),
        (
            "native/src/other.rs".to_string(),
            "const C: &str = \"/graph/context\";\n#[cfg(test)]\nmod t {\n const X: &str = \"/after/test\";\n}\n"
                .to_string(),
        ),
        (
            "native/tests/routes.rs".to_string(),
            "const ONLY_IN_TESTS: &str = \"/graph/context\";".to_string(),
        ),
        (
            "native/src/z_long.rs".to_string(),
            "const P: &str = \"/api/v1/\";".to_string(),
        ),
        (
            "native/src/c_tie.rs".to_string(),
            "const T1: &str = \"/tie\";".to_string(),
        ),
        (
            "native/src/b_tie.rs".to_string(),
            "const T2: &str = \"/tie\";".to_string(),
        ),
    ];

    let got = bridge_links_from_sources(&ts, &rs);
    let expected: Vec<(String, String)> = [
        ("web/src/api.ts", "native/src/b_tie.rs"),
        ("web/src/api.ts", "native/src/other.rs"),
        ("web/src/api.ts", "native/src/routes.rs"),
        ("web/src/api.ts", "native/src/z_long.rs"),
        ("web/src/other.ts", "native/src/routes.rs"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(got, expected);

    let unique: BTreeSet<_> = got.iter().collect();
    assert_eq!(unique.len(), got.len());
}
