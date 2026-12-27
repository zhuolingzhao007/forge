use super::*;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-lab-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_snapshot(storage: Arc<Storage>, data_dir: &Path) -> ProjectSnapshot {
    let project_root = data_dir.join("project");
    std::fs::create_dir_all(project_root.join("src")).unwrap();
    std::fs::write(project_root.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    let objects = ObjectStore::new(data_dir, storage);
    objects
        .capture_snapshot(
            &ProjectId::from("p1"),
            &project_root,
            &forge_artifacts::CaptureOptions::default(),
        )
        .unwrap()
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn candidate_layer_materialize_build_bundle_and_promotion_rollback() {
    let dir = temp_dir("lifecycle");
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
    let snapshot = seed_snapshot(storage.clone(), &data_dir);
    let service = LabService::new(storage.clone(), &data_dir);

    let candidate = service
        .create_candidate(Some("p1"), snapshot.id.as_str(), None)
        .unwrap();
    assert_eq!(candidate.status, "created");
    service
        .write_candidate_file(
            candidate.id.as_str(),
            "src/candidate.txt",
            b"candidate source\n",
        )
        .unwrap();
    let materialized = service
        .materialize_candidate(candidate.id.as_str())
        .unwrap();
    assert_eq!(materialized.file_count, 2);
    let slot = PathBuf::from(
        &service
            .get_candidate(candidate.id.as_str())
            .unwrap()
            .slot_path,
    );
    assert_eq!(
        std::fs::read_to_string(slot.join("src/candidate.txt")).unwrap(),
        "candidate source\n"
    );
    assert_eq!(
        std::fs::read_to_string(slot.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n"
    );
    // original project directory is untouched
    assert!(!data_dir.join("project/src/candidate.txt").exists());

    let built = service
            .build_candidate(
                candidate.id.as_str(),
                BuildSpec {
                    program: "sh".into(),
                    args: vec![
                        "-c".into(),
                        "mkdir -p target/debug && printf '#!/bin/sh\\necho candidate-ok\\n' > target/debug/custom-app && chmod +x target/debug/custom-app".into(),
                    ],
                    binary_rel: Some("target/debug/custom-app".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    assert_eq!(built.status, "built", "manifest: {}", built.manifest);
    assert!(
        built.manifest["build"]["artifacts"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    assert!(built.build_log_blob.is_some());

    let bundle1 = service
        .create_runtime_bundle(candidate.id.as_str(), "forge", "candidate-1", "0.1.1")
        .unwrap();
    assert_eq!(bundle1.revision, 1);
    assert_eq!(bundle1.manifest["binary"]["exists"], true);
    // approve required
    assert!(service
        .promote_bundle(
            bundle1.id.as_str(),
            None,
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID
        )
        .is_err());
    let (promotion, pointer) = service
        .promote_bundle(
            bundle1.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(promotion.new_revision, Some(1));
    assert_eq!(pointer.active_revision, 1);
    assert_eq!(
        service
            .active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap()
            .unwrap()
            .id,
        bundle1.id
    );

    // second candidate bundle -> promote -> rollback
    let candidate2 = service
        .create_candidate(Some("p1"), snapshot.id.as_str(), None)
        .unwrap();
    service
        .write_candidate_file(candidate2.id.as_str(), "src/candidate.txt", b"v2\n")
        .unwrap();
    service
        .materialize_candidate(candidate2.id.as_str())
        .unwrap();
    service
        .build_candidate(
            candidate2.id.as_str(),
            BuildSpec {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "mkdir -p target/debug && printf '#!/bin/sh\\necho v2\\n' > target/debug/custom-app"
                        .into(),
                ],
                binary_rel: Some("target/debug/custom-app".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let bundle2 = service
        .create_runtime_bundle(candidate2.id.as_str(), "forge", "candidate-2", "0.1.2")
        .unwrap();
    assert_eq!(bundle2.revision, 2);
    service
        .promote_bundle(
            bundle2.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(
        service
            .active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap()
            .unwrap()
            .revision,
        2
    );
    assert_eq!(
        service.get_bundle(bundle1.id.as_str()).unwrap().status,
        "retired"
    );
    let (rollback, pointer2) = service
        .rollback_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
        .unwrap();
    assert_eq!(rollback.decision, "rolled_back");
    assert_eq!(pointer2.active_revision, 1);
    assert_eq!(
        service
            .active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .unwrap()
            .unwrap()
            .id,
        bundle1.id
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn first_bundle_rollback_deactivates_to_baseline() {
    let dir = temp_dir("first-rollback");
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
    let snapshot = seed_snapshot(storage.clone(), &data_dir);
    let service = LabService::new(storage.clone(), &data_dir);
    let candidate = service
        .create_candidate(Some("p1"), snapshot.id.as_str(), None)
        .unwrap();
    service
        .materialize_candidate(candidate.id.as_str())
        .unwrap();
    service
            .build_candidate(
                candidate.id.as_str(),
                BuildSpec {
                    program: "sh".into(),
                    args: vec![
                        "-c".into(),
                        "mkdir -p target/debug && printf '#!/bin/sh\\necho v1\\n' > target/debug/custom-app && chmod +x target/debug/custom-app".into(),
                    ],
                    binary_rel: Some("target/debug/custom-app".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    let bundle = service
        .create_runtime_bundle(candidate.id.as_str(), "forge", "candidate-1", "0.1.1")
        .unwrap();
    let (_, pointer) = service
        .promote_bundle(
            bundle.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(pointer.active_revision, 1);
    assert!(pointer.previous_revision.is_none());
    // First activation has no previous bundle: rollback returns to the baseline (rev 0).
    let (rollback, pointer2) = service
        .rollback_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
        .unwrap();
    assert_eq!(rollback.decision, "rolled_back");
    assert_eq!(rollback.new_revision, Some(0));
    assert_eq!(pointer2.active_revision, 0);
    assert_eq!(pointer2.previous_revision, Some(1));
    assert!(service
        .active_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
        .unwrap()
        .is_none());
    assert_eq!(
        service.get_bundle(bundle.id.as_str()).unwrap().status,
        "retired"
    );
    // Promoting the same bundle again works, and rollback deactivates again.
    let (_, pointer3) = service
        .promote_bundle(
            bundle.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(pointer3.active_revision, 1);
    let (_, pointer4) = service
        .rollback_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
        .unwrap();
    assert_eq!(pointer4.active_revision, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn runtime_bundle_requires_sandboxed_build_and_unchanged_binary() {
    let dir = temp_dir("provenance");
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
    let snapshot = seed_snapshot(storage.clone(), &data_dir);
    let service = LabService::new(storage.clone(), &data_dir);
    let candidate = service
        .create_candidate(Some("p1"), snapshot.id.as_str(), None)
        .unwrap();
    service
        .materialize_candidate(candidate.id.as_str())
        .unwrap();
    // An unsandboxed build cannot be bundled.
    let unsandboxed = service
        .build_candidate(
            candidate.id.as_str(),
            BuildSpec {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "mkdir -p target/debug && printf '#!/bin/sh\\necho v1\\n' > target/debug/custom-app"
                        .into(),
                ],
                binary_rel: Some("target/debug/custom-app".into()),
                sandbox: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(unsandboxed.status, "built");
    assert_eq!(unsandboxed.manifest["build"]["sandboxed"], false);
    assert!(service
        .create_runtime_bundle(candidate.id.as_str(), "forge", "bad", "0.1.0")
        .is_err());

    // Sandboxed build succeeds, but tampering with the binary afterwards is rejected.
    let built = service
        .build_candidate(
            candidate.id.as_str(),
            BuildSpec {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "mkdir -p target/debug && printf '#!/bin/sh\\necho v2\\n' > target/debug/custom-app"
                        .into(),
                ],
                binary_rel: Some("target/debug/custom-app".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(built.status, "built", "manifest: {}", built.manifest);
    assert_eq!(built.manifest["build"]["sandboxed"], true);
    let slot = PathBuf::from(&built.slot_path);
    std::fs::write(slot.join("target/debug/custom-app"), "tampered").unwrap();
    let err = service
        .create_runtime_bundle(candidate.id.as_str(), "forge", "tampered", "0.1.1")
        .unwrap_err();
    assert!(err.to_string().contains("changed after build"), "{err}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bundle_pi_runtime_dir_requires_node_modules() {
    let dir = temp_dir("pi-runtime-dir");
    let pi = dir.join("slot/runtime/pi");
    std::fs::create_dir_all(pi.join("dist")).unwrap();
    std::fs::write(pi.join("dist/main.js"), "console.log('hi')").unwrap();
    let manifest = json!({
        "pi_runtime_dist": { "path": pi.join("dist/main.js").to_string_lossy() }
    });
    // Snapshot excludes gitignored node_modules: bundle runtime is unusable.
    assert_eq!(bundle_pi_runtime_dir(&manifest), None);
    std::fs::create_dir_all(pi.join("node_modules")).unwrap();
    assert_eq!(bundle_pi_runtime_dir(&manifest), Some(pi.clone()));
    // Missing dist/main.js also yields None.
    let missing = json!({
        "pi_runtime_dist": { "path": dir.join("nope/dist/main.js").to_string_lossy() }
    });
    assert_eq!(bundle_pi_runtime_dir(&missing), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bundle_carries_desktop_ui_and_promotion_hot_updates_it() {
    let dir = temp_dir("desktop-ui-bundle");
    let data_dir = dir.join("data");
    let repo_root = dir.join("repo");
    std::fs::create_dir_all(repo_root.join("apps/desktop/ui/src")).unwrap();
    std::fs::write(
        repo_root.join("apps/desktop/ui/src/foo.tsx"),
        "export const foo = 'old';\n",
    )
    .unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    let storage = Arc::new(Storage::open(data_dir.join("forge.db")).unwrap());
    let snapshot = seed_snapshot(storage.clone(), &data_dir);
    let service = LabService::new(storage.clone(), &data_dir).with_desktop_ui_repo_root(&repo_root);

    let candidate = service
        .create_candidate(Some("p1"), snapshot.id.as_str(), None)
        .unwrap();
    service
        .write_candidate_file(
            candidate.id.as_str(),
            "apps/desktop/ui/src/foo.tsx",
            b"export const foo = 'new';\n",
        )
        .unwrap();
    service
        .materialize_candidate(candidate.id.as_str())
        .unwrap();
    // Simulate sandboxed NSH output with no standalone executable.
    let mut candidate = service.get_candidate(candidate.id.as_str()).unwrap();
    let slot = PathBuf::from(&candidate.slot_path);
    let out_dir = slot.join(".forge-desktop-ui-out");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(out_dir.join("bundle.nshc"), b"nshc-bytes").unwrap();
    std::fs::write(out_dir.join("bundle.js"), b"js-bytes").unwrap();
    std::fs::write(out_dir.join("app.json"), b"{\"name\":\"ui\"}").unwrap();
    let artifacts = ["bundle.nshc", "bundle.js", "app.json"].map(|name| {
        let bytes = std::fs::read(out_dir.join(name)).unwrap();
        json!({"name": name, "blake3": blake3::hash(&bytes).to_hex().to_string()})
    });
    candidate.status = "built".into();
    candidate.manifest["build"] = json!({"sandboxed": true, "success": true});
    candidate.manifest["desktop_ui_build"] = json!({
        "success": true,
        "exit_code": 0,
        "duration_ms": 150,
        "out_dir": out_dir.to_string_lossy(),
        "artifacts": artifacts,
        "assets_count": 0,
        "sandboxed": true,
    });
    service.storage.update_lab_candidate(&candidate).unwrap();
    std::fs::write(out_dir.join("bundle.nshc"), b"changed").unwrap();
    assert!(service.create_runtime_bundle(candidate.id.as_str(), "forge", "bad", "0.1.2").is_err());
    std::fs::write(out_dir.join("bundle.nshc"), b"nshc-bytes").unwrap();

    let bundle = service
        .create_runtime_bundle(candidate.id.as_str(), "forge", "ui-bundle", "0.1.2")
        .unwrap();
    assert!(bundle.manifest["binary"].is_null());
    let ui = &bundle.manifest["desktop_ui"];
    assert_eq!(ui["built"], true);
    assert_eq!(ui["files"].as_array().unwrap().len(), 1);
    assert_eq!(ui["files"][0]["path"], "apps/desktop/ui/src/foo.tsx");
    assert!(ui["files"][0]["bundle_path"]
        .as_str()
        .unwrap()
        .contains("evolution-ui-bundles"));
    let out_artifacts = ui["out_artifacts"].as_array().unwrap();
    assert_eq!(out_artifacts.len(), 3);
    assert!(PathBuf::from(out_artifacts[0]["path"].as_str().unwrap()).is_file());

    let (_promo, pointer) = service
        .promote_bundle(
            bundle.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
        )
        .unwrap();
    assert_eq!(pointer.active_revision, 1);
    // Hot update wrote the live UI file and backed up the old content.
    assert_eq!(
        std::fs::read_to_string(repo_root.join("apps/desktop/ui/src/foo.tsx")).unwrap(),
        "export const foo = 'new';\n"
    );
    let marker = crate::evolution::desktop_ui_active_marker(&data_dir).unwrap();
    assert_eq!(marker["bundleId"], bundle.id.as_str());
    assert_eq!(marker["files"].as_array().unwrap().len(), 1);
    let backup = data_dir
        .join("evolution-ui-backups")
        .join(bundle.id.as_str())
        .join("files/src/foo.tsx");
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "export const foo = 'old';\n"
    );

    let (_rec, pointer2) = service
        .rollback_bundle("forge", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID, Some("tester"))
        .unwrap();
    assert_eq!(pointer2.active_revision, 0);
    assert_eq!(
        std::fs::read_to_string(repo_root.join("apps/desktop/ui/src/foo.tsx")).unwrap(),
        "export const foo = 'old';\n"
    );
    assert!(crate::evolution::desktop_ui_active_marker(&data_dir).is_none());
    let _ = std::fs::remove_dir_all(dir);
}
