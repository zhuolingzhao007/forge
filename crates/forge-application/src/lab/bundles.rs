use super::*;

impl LabService {
    pub fn create_runtime_bundle(
        &self,
        candidate_id: &str,
        target_id: &str,
        label: &str,
        version: &str,
    ) -> Result<RuntimeBundle, ForgeError> {
        let candidate = self.get_candidate(candidate_id)?;
        if !matches!(candidate.status.as_str(), "built" | "promoted") {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be built before creating a runtime bundle (status={})",
                candidate.id, candidate.status
            )));
        }
        if candidate.manifest["build"]["sandboxed"].as_bool() != Some(true) {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be built inside the macOS sandbox before creating a runtime bundle",
                candidate.id
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        let binary = if let Some(rel) = candidate.manifest["binary_rel"].as_str() {
            let meta = artifact_metadata(&slot, rel)?.ok_or_else(|| {
                ForgeError::InvalidInput(format!("candidate binary not found in slot: {rel}"))
            })?;
            if !candidate.manifest["build"]["artifacts"]
                .as_array()
                .is_some_and(|artifacts| artifacts.contains(&meta))
            {
                return Err(ForgeError::InvalidInput(format!(
                    "candidate binary {rel} changed after build; rebuild before creating a runtime bundle"
                )));
            }
            json!({
                "rel": rel,
                "path": slot.join(rel),
                "exists": true,
                "bytes": meta["bytes"],
                "blake3": meta["blake3"],
            })
        } else {
            let build = &candidate.manifest["desktop_ui_build"];
            if build["success"] != true || build["sandboxed"] != true {
                return Err(ForgeError::InvalidInput("请先在沙箱中构建桌面应用".into()));
            }
            Value::Null
        };
        let bundle_id = RuntimeBundleId::new();
        // Desktop UI payload: built artifacts (`nsh build`) plus the desktop-UI
        // source files modified by the patch, copied into the bundle's own dir
        // so promotion can hot-update the live desktop app without touching the
        // candidate slot.
        let mut desktop_ui = Value::Null;
        if let Some(ui_build) = candidate
            .manifest
            .get("desktop_ui_build")
            .filter(|b| b.get("success").and_then(Value::as_bool) == Some(true))
        {
            let bundle_ui_dir =
                crate::evolution::desktop_ui_bundle_dir(&self.data_dir, bundle_id.as_str());
            let files_dir = bundle_ui_dir.join("files");
            let out_bundle_dir = bundle_ui_dir.join("out");
            let mut ui_files: Vec<Value> = Vec::new();
            let modified: Vec<String> = candidate
                .manifest
                .get("modified_paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            for rel in modified {
                if !rel.starts_with(crate::evolution::DESKTOP_UI_APP_REL) {
                    continue;
                }
                let clean = crate::evolution::validate_patch_path(&rel)
                    .map_err(|e| ForgeError::InvalidInput(e.to_string()))?;
                let src = slot.join(&clean);
                if !src.is_file() {
                    continue;
                }
                let dst = files_dir.join(&clean);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&src, &dst)?;
                let bytes = std::fs::read(&dst)?;
                ui_files.push(json!({
                    "path": clean,
                    "blake3": blake3::hash(&bytes).to_hex().to_string(),
                    "bytes": bytes.len(),
                    "bundle_path": dst.to_string_lossy(),
                }));
            }
            let out_dir = slot.join(".forge-desktop-ui-out");
            let mut out_artifacts: Vec<Value> = Vec::new();
            let artifacts = ui_build["artifacts"].as_array().ok_or_else(|| {
                ForgeError::InvalidInput("缺少桌面构建产物清单".into())
            })?;
            for name in ["bundle.nshc", "bundle.js", "app.json"] {
                let expected = artifacts.iter().find(|item| item["name"] == name);
                if expected.is_none() && name != "bundle.nshc" {
                    continue;
                }
                let bytes = std::fs::read(out_dir.join(name))?;
                let hash = blake3::hash(&bytes).to_hex().to_string();
                if expected.and_then(|a| a["blake3"].as_str()) != Some(hash.as_str()) {
                    return Err(ForgeError::InvalidInput(format!(
                        "桌面构建产物 {name} 已变更，请重新构建"
                    )));
                }
                let dst = out_bundle_dir.join(name);
                std::fs::create_dir_all(&out_bundle_dir)?;
                std::fs::write(&dst, &bytes)?;
                out_artifacts.push(json!({
                    "name": name,
                    "path": dst.to_string_lossy(),
                    "bytes": bytes.len(),
                    "blake3": hash,
                }));
            }
            desktop_ui = json!({
                "app_dir_rel": crate::evolution::DESKTOP_UI_APP_REL,
                "built": true,
                "hot_update": true,
                "out_artifacts": out_artifacts,
                "files": ui_files,
                "assets_count": ui_build.get("assets_count"),
                "build": ui_build,
                "bundle_dir": bundle_ui_dir.to_string_lossy(),
            });
        }
        let mut pi_runtime = slot.join("runtime/pi/dist/main.js");
        let mut pi_runtime_source = "candidate-slot";
        if !pi_runtime.is_file() {
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Some(raw) = std::env::var_os("FORGE_PI_RUNTIME_DIST") {
                candidates.push(PathBuf::from(raw));
            }
            if let Ok(exe) = std::env::current_exe() {
                let mut dir = exe.parent().map(PathBuf::from);
                for _ in 0..4 {
                    let Some(current) = dir else { break };
                    candidates.push(current.join("runtime/pi/dist/main.js"));
                    dir = current.parent().map(PathBuf::from);
                }
            }
            candidates
                .push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/pi/dist/main.js"));
            if let Some(host_dist) = candidates.into_iter().find(|path| path.is_file()) {
                let dist_dir = host_dist.parent().unwrap_or(Path::new("."));
                let target_dir = slot.join("runtime/pi/dist");
                copy_dir_files(dist_dir, &target_dir)?;
                pi_runtime = target_dir.join("main.js");
                pi_runtime_source = "host-fallback";
            }
        }
        let resources = slot.join("resources");
        let now = now_millis();
        let manifest = json!({
            "target_id": target_id,
            "label": label,
            "version": version,
            "candidate_id": candidate.id.as_str(),
            "source_snapshot": candidate.manifest.get("materialized_snapshot").cloned().unwrap_or(Value::Null),
            "base_snapshot": candidate.base_snapshot_id,
            "slot_path": candidate.slot_path,
            "binary": binary,
            "pi_runtime_dist": {
                "path": pi_runtime.to_string_lossy(),
                "exists": pi_runtime.is_file(),
                "source": pi_runtime_source,
                "node_modules": pi_runtime
                    .parent()
                    .and_then(Path::parent)
                    .map(|root| root.join("node_modules").is_dir())
                    .unwrap_or(false),
            },
            "resources_dir": {
                "path": resources.to_string_lossy(),
                "exists": resources.is_dir(),
            },
            "protocol": {
                "runtime_wire": "ndjson-jsonrpc-2.0",
                "schema_version": env!("CARGO_PKG_VERSION"),
            },
            "build": candidate.manifest.get("build").cloned().unwrap_or(Value::Null),
            "desktop_ui": desktop_ui,
            "created_at": now,
        });
        let manifest_hash = blake3::hash(serde_json::to_string(&manifest)?.as_bytes())
            .to_hex()
            .to_string();
        let revision = self.storage.max_runtime_bundle_revision(target_id)? + 1;
        let bundle = RuntimeBundle {
            id: bundle_id,
            candidate_id: Some(candidate.id.to_string()),
            target_id: target_id.to_string(),
            revision,
            label: label.to_string(),
            version: version.to_string(),
            manifest,
            manifest_hash,
            status: "candidate".into(),
            created_at: now,
            updated_at: now,
        };
        self.storage.insert_runtime_bundle(&bundle)?;
        Ok(bundle)
    }

    pub fn get_bundle(&self, id: &str) -> Result<RuntimeBundle, ForgeError> {
        self.storage
            .get_runtime_bundle(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("runtime bundle not found: {id}")))
    }

    pub fn list_bundles(
        &self,
        target_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RuntimeBundle>, ForgeError> {
        Ok(self.storage.list_runtime_bundles(target_id, limit)?)
    }

    pub fn active_bundle(
        &self,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<Option<RuntimeBundle>, ForgeError> {
        let Some(pointer) = self.storage.get_active_revision(
            RUNTIME_BUNDLE_TARGET_KIND,
            target_id,
            scope_kind,
            scope_id,
        )?
        else {
            return Ok(None);
        };
        Ok(self
            .storage
            .get_runtime_bundle_by_revision(target_id, pointer.active_revision)?)
    }

    /// Explicit-approval promotion of a candidate bundle to the active pointer.
    pub fn promote_bundle(
        &self,
        bundle_id: &str,
        approved_by: Option<&str>,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let approver = approved_by
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ForgeError::InvalidInput(
                    "runtime bundle promotion requires an approver".into(),
                )
            })?;
        let mut bundle = self.get_bundle(bundle_id)?;
        if bundle.status == "active" {
            return Err(ForgeError::InvalidInput(
                "runtime bundle is already active".into(),
            ));
        }
        let previous_pointer = self.storage.get_active_revision(
            RUNTIME_BUNDLE_TARGET_KIND,
            &bundle.target_id,
            scope_kind,
            scope_id,
        )?;
        if let Some(pointer) = &previous_pointer {
            if let Some(previous_bundle) = self
                .storage
                .get_runtime_bundle_by_revision(&bundle.target_id, pointer.active_revision)?
            {
                if previous_bundle.id != bundle.id {
                    self.storage.update_runtime_bundle_status(
                        previous_bundle.id.as_str(),
                        "retired",
                        now_millis(),
                    )?;
                }
            }
        }
        // Desktop UI hot update: write the bundle's desktop-UI files into the
        // live app dir (backed up for rollback); the running `nsh run` dev
        // server watches the dir and hot-reloads the UI.
        let desktop_ui_hot_update = crate::evolution::apply_bundle_desktop_ui_in(
            &self.data_dir,
            bundle.id.as_str(),
            bundle.revision,
            &bundle.manifest,
            self.desktop_ui_repo_root.as_deref(),
        )?;
        let now = now_millis();
        self.storage
            .update_runtime_bundle_status(bundle.id.as_str(), "active", now)?;
        bundle.status = "active".into();
        bundle.updated_at = now;
        if let Some(candidate_id) = &bundle.candidate_id {
            if let Ok(mut candidate) = self.get_candidate(candidate_id) {
                candidate.status = "promoted".into();
                candidate.updated_at = now;
                self.storage.update_lab_candidate(&candidate)?;
            }
        }
        let pointer = ActiveRevisionPointer {
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: bundle.target_id.clone(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: bundle.revision,
            previous_revision: previous_pointer.as_ref().map(|p| p.active_revision),
            generation: previous_pointer.map(|p| p.generation + 1).unwrap_or(1),
            updated_at: now,
        };
        self.storage.set_active_revision(&pointer)?;
        let mut evidence = json!({"bundle_id": bundle.id.as_str(), "revision": bundle.revision});
        if let Some(ui) = &desktop_ui_hot_update {
            evidence["desktop_ui_hot_update"] = ui.clone();
        }
        let promotion = PromotionRecord {
            id: PromotionId::new(),
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: bundle.target_id.clone(),
            old_revision: pointer.previous_revision,
            new_revision: Some(bundle.revision),
            decision: "promoted".into(),
            approved_by: Some(approver.to_string()),
            created_at: now,
            rolled_back_at: None,
            override_reason: None,
            evidence_json: evidence,
        };
        self.storage.insert_promotion(&promotion)?;
        Ok((promotion, pointer))
    }

    /// Switch the active pointer back to the previous bundle revision, or to the
    /// original (baseline) Forge when this is the first promoted bundle.
    pub fn rollback_bundle(
        &self,
        target_id: &str,
        scope_kind: &str,
        scope_id: &str,
        approved_by: Option<&str>,
    ) -> Result<(PromotionRecord, ActiveRevisionPointer), ForgeError> {
        let pointer = self
            .storage
            .get_active_revision(RUNTIME_BUNDLE_TARGET_KIND, target_id, scope_kind, scope_id)?
            .ok_or_else(|| {
                ForgeError::InvalidInput("no active runtime bundle for target".into())
            })?;
        let now = now_millis();
        let previous_revision = pointer.previous_revision.unwrap_or(0);
        let previous_bundle = if previous_revision > 0 {
            Some(
                self.storage
                    .get_runtime_bundle_by_revision(target_id, previous_revision)?
                    .ok_or_else(|| {
                        ForgeError::InvalidInput(format!(
                            "previous runtime bundle revision {previous_revision} not found"
                        ))
                    })?,
            )
        } else {
            None
        };
        let current_bundle = self
            .storage
            .get_runtime_bundle_by_revision(target_id, pointer.active_revision)?;
        let desktop_ui_rollback = match &current_bundle {
            Some(current) => crate::evolution::rollback_bundle_desktop_ui(
                &self.data_dir,
                Some(current.id.as_str()),
            )?,
            None => None,
        };
        if let Some(current) = &current_bundle {
            self.storage
                .update_runtime_bundle_status(current.id.as_str(), "retired", now)?;
        }
        if let Some(previous_bundle) = &previous_bundle {
            self.storage.update_runtime_bundle_status(
                previous_bundle.id.as_str(),
                "active",
                now,
            )?;
        }
        self.storage.mark_latest_promotion_rolled_back(
            RUNTIME_BUNDLE_TARGET_KIND,
            target_id,
            now,
        )?;
        let new_pointer = ActiveRevisionPointer {
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: target_id.to_string(),
            scope_kind: scope_kind.to_string(),
            scope_id: scope_id.to_string(),
            active_revision: previous_revision,
            previous_revision: Some(pointer.active_revision),
            generation: pointer.generation + 1,
            updated_at: now,
        };
        self.storage.set_active_revision(&new_pointer)?;
        let mut evidence = json!({"previous_bundle_revision": previous_revision});
        if let Some(ui) = &desktop_ui_rollback {
            evidence["desktop_ui_rollback"] = ui.clone();
        }
        let record = PromotionRecord {
            id: PromotionId::new(),
            target_kind: RUNTIME_BUNDLE_TARGET_KIND.to_string(),
            target_id: target_id.to_string(),
            old_revision: Some(pointer.active_revision),
            new_revision: Some(previous_revision),
            decision: "rolled_back".into(),
            approved_by: approved_by.map(|s| s.to_string()),
            created_at: now,
            rolled_back_at: None,
            override_reason: None,
            evidence_json: evidence,
        };
        self.storage.insert_promotion(&record)?;
        Ok((record, new_pointer))
    }
}
