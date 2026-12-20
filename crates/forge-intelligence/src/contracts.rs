//! Contract registry shared across a team run: frozen contracts unblock consumers
//! before the producer task is completely finished, duplicate ownership is rejected,
//! and contract changes notify consumers and invalidate dependent evidence.
use forge_domain::now_millis;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PlanContract {
    pub id: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub frozen: bool,
    #[serde(default)]
    pub consumers: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisteredContract {
    #[serde(flatten)]
    pub contract: PlanContract,
    pub fingerprint: String,
    pub ready: bool,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractChange {
    pub contract_id: String,
    pub from_revision: u64,
    pub to_revision: u64,
    pub from_fingerprint: String,
    pub to_fingerprint: String,
    pub changed_at_ms: i64,
    #[serde(default)]
    pub notified_consumers: Vec<String>,
    #[serde(default)]
    pub invalidated_evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContractRegistry {
    #[serde(default)]
    pub contracts: Vec<RegisteredContract>,
    #[serde(default)]
    pub changes: Vec<ContractChange>,
}

fn fingerprint(contract: &PlanContract) -> String {
    let mut payload = contract.clone();
    payload.consumers.sort();
    payload.paths.sort();
    let canonical = serde_json::to_string(&payload).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()[..16].to_string()
}

fn paths_overlap(a: &str, b: &str) -> bool {
    forge_domain::paths::patterns_overlap(a, b) || a == b
}

impl ContractRegistry {
    pub fn from_plan(contracts: &[PlanContract]) -> Result<Self, Vec<String>> {
        let mut registry = Self::default();
        let mut errors = Vec::new();
        for contract in contracts {
            if let Err(err) = registry.register(contract.clone()) {
                errors.push(err);
            }
        }
        if errors.is_empty() {
            Ok(registry)
        } else {
            Err(errors)
        }
    }

    pub fn register(&mut self, contract: PlanContract) -> Result<(), String> {
        if contract.id.trim().is_empty() {
            return Err("contract id is required".into());
        }
        if self.contracts.iter().any(|c| c.contract.id == contract.id) {
            return Err(format!("duplicate contract id: {}", contract.id));
        }
        for existing in &self.contracts {
            for mine in &contract.paths {
                for theirs in &existing.contract.paths {
                    if paths_overlap(mine, theirs) {
                        return Err(format!(
                            "duplicate contract ownership: {} and {} both claim {} (conflicts with {})",
                            contract.id, existing.contract.id, mine, theirs
                        ));
                    }
                }
            }
        }
        let fp = fingerprint(&contract);
        let ready = contract.frozen;
        self.contracts.push(RegisteredContract { contract, fingerprint: fp, ready, revision: 1 });
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&RegisteredContract> {
        self.contracts.iter().find(|c| c.contract.id == id)
    }

    pub fn ready_ids(&self) -> Vec<String> {
        self.contracts.iter().filter(|c| c.ready).map(|c| c.contract.id.clone()).collect()
    }

    pub fn consumers_of(&self, id: &str) -> Vec<String> {
        self.get(id).map(|c| c.contract.consumers.clone()).unwrap_or_default()
    }

    /// Contracts owned by a task (ready or not) plus contracts it consumes.
    pub fn contracts_for_task(&self, task_id: &str) -> Vec<&RegisteredContract> {
        self.contracts
            .iter()
            .filter(|c| c.contract.owner.as_deref() == Some(task_id) || c.contract.consumers.iter().any(|t| t == task_id))
            .collect()
    }

    /// Mark contracts owned by a finished producer ready. Returns ids that became ready.
    pub fn mark_ready_for_task(&mut self, task_id: &str) -> Vec<String> {
        let mut became = Vec::new();
        for entry in &mut self.contracts {
            if entry.contract.owner.as_deref() == Some(task_id) && !entry.ready {
                entry.ready = true;
                became.push(entry.contract.id.clone());
            }
        }
        became
    }

    /// Publish a new contract revision. Returns consumers to notify and evidence to
    /// invalidate (consumer task ids + contract path patterns).
    pub fn apply_change(&mut self, id: &str, version: Option<String>, paths: Vec<String>) -> Result<&ContractChange, String> {
        let Some(index) = self.contracts.iter().position(|c| c.contract.id == id) else {
            return Err(format!("unknown contract: {id}"));
        };
        let entry = &mut self.contracts[index];
        let from_revision = entry.revision;
        let from_fingerprint = entry.fingerprint.clone();
        let mut updated = entry.contract.clone();
        if let Some(version) = version {
            updated.version = Some(version);
        }
        if !paths.is_empty() {
            updated.paths = paths;
        }
        let to_fingerprint = fingerprint(&updated);
        if to_fingerprint == from_fingerprint {
            return Err(format!("contract {id} unchanged"));
        }
        entry.revision += 1;
        entry.fingerprint = to_fingerprint.clone();
        entry.contract = updated;
        let consumers = entry.contract.consumers.clone();
        let to_revision = entry.revision;
        let change = ContractChange {
            contract_id: id.to_string(),
            from_revision,
            to_revision,
            from_fingerprint,
            to_fingerprint,
            changed_at_ms: now_millis(),
            notified_consumers: consumers.clone(),
            invalidated_evidence: consumers,
        };
        self.changes.push(change);
        Ok(self.changes.last().unwrap())
    }

    /// True when every non-frozen contract consumed by a task is not yet ready.
    pub fn waiting_contracts(&self, task_id: &str) -> Vec<String> {
        self.contracts
            .iter()
            .filter(|c| c.contract.consumers.iter().any(|t| t == task_id) && !c.ready)
            .map(|c| c.contract.id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract(id: &str, owner: &str, paths: &[&str], frozen: bool, consumers: &[&str]) -> PlanContract {
        PlanContract {
            id: id.into(),
            owner: Some(owner.into()),
            version: Some("v1".into()),
            paths: paths.iter().map(|s| s.to_string()).collect(),
            frozen,
            consumers: consumers.iter().map(|s| s.to_string()).collect(),
            description: None,
        }
    }

    #[test]
    fn frozen_contracts_are_ready_immediately_and_owned_ones_when_producer_finishes() {
        let mut reg = ContractRegistry::from_plan(&[
            contract("api", "backend", &["src/api/**"], true, &["ui"]),
            contract("types", "backend", &["src/types.ts"], false, &["ui"]),
        ])
        .unwrap();
        assert_eq!(reg.ready_ids(), vec!["api"]);
        assert_eq!(reg.waiting_contracts("ui"), vec!["types"]);
        let became = reg.mark_ready_for_task("backend");
        assert_eq!(became, vec!["types"]);
        assert!(reg.waiting_contracts("ui").is_empty());
        assert_eq!(reg.contracts_for_task("ui").len(), 2);
        assert_eq!(reg.mark_ready_for_task("backend").len(), 0);
    }

    #[test]
    fn duplicate_ids_and_overlapping_paths_are_rejected() {
        let errs = ContractRegistry::from_plan(&[
            contract("a", "t1", &["src/api/**"], true, &[]),
            contract("a", "t2", &["src/other/**"], true, &[]),
        ])
        .unwrap_err();
        assert!(errs.iter().any(|e| e.contains("duplicate contract id")));
        let errs = ContractRegistry::from_plan(&[
            contract("a", "t1", &["src/api/**"], true, &[]),
            contract("b", "t2", &["src/api/user.ts"], true, &[]),
        ])
        .unwrap_err();
        assert!(errs.iter().any(|e| e.contains("duplicate contract ownership")));
    }

    #[test]
    fn change_notifies_consumers_and_invalidates_evidence() {
        let mut reg = ContractRegistry::from_plan(&[
            contract("api", "backend", &["src/api/**"], true, &["ui", "docs"]),
        ])
        .unwrap();
        let change = reg.apply_change("api", Some("v2".into()), vec!["src/api/**".into()]).unwrap();
        assert_eq!(change.notified_consumers, vec!["ui", "docs"]);
        assert_eq!(change.invalidated_evidence, vec!["ui", "docs"]);
        assert_eq!(change.to_revision, 2);
        assert!(reg.apply_change("api", Some("v2".into()), vec!["src/api/**".into()]).is_err());
    }
}
