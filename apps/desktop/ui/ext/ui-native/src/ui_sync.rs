//! Wake hints are process-local. The actual data and cursors live in /live,
//! /events and the Mission routes, including after a timeout or a restart.
use forge_protocol::desktop::{SyncVersion, SyncWaitRequest, SyncWaitResponse};
use forge_store::MissionChange;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::watch;

const MAX_WAIT_MS: u64 = 5_000;

static CHANGES: LazyLock<watch::Sender<SyncVersion>> = LazyLock::new(|| {
    watch::channel(SyncVersion {
        epoch: format!("{}-{}", std::process::id(), crate::now_ms()),
        runs: 0,
        mission: 0,
        trace: 0,
        project: Some(0),
    })
    .0
});

pub(super) fn project_changed() {
    CHANGES.send_modify(|version| *version.project.get_or_insert(0) += 1);
}

pub(super) fn runs_changed() {
    CHANGES.send_modify(|version| version.runs += 1);
}

pub(super) fn subscribe() -> watch::Receiver<SyncVersion> {
    CHANGES.subscribe()
}

pub(super) fn mission_changed(change: MissionChange) {
    CHANGES.send_modify(|version| match change {
        MissionChange::State => version.mission += 1,
        MissionChange::Trace => version.trace += 1,
    });
}

pub(super) async fn wait_for_changes(body: &str) -> Result<String, String> {
    let request: SyncWaitRequest =
        serde_json::from_str(body).map_err(|error| format!("invalid /sync/wait query: {error}"))?;
    // NSH drives this future outside Tokio. Only the timer and the receiver
    // need Tokio's executor. No blocking worker or SQLite lock is held.
    let response = crate::host_runtime::tokio_rt()
        .spawn(wait(CHANGES.subscribe(), request))
        .await
        .map_err(|error| error.to_string())?;
    serde_json::to_string(&response).map_err(|error| error.to_string())
}

async fn wait(
    mut changes: watch::Receiver<SyncVersion>,
    request: SyncWaitRequest,
) -> SyncWaitResponse {
    let limit = Duration::from_millis(request.wait_ms.min(MAX_WAIT_MS));
    // wait_for tests the latest value after subscribing, even when writers
    // published between the previous read and the start of this request.
    let ready = changes.wait_for(|now| {
        let Some(since) = &request.since else {
            return true;
        };
        now.epoch != since.epoch
            || (request.runs && now.runs != since.runs)
            || (request.mission && (now.mission != since.mission || now.trace != since.trace))
            || (request.project == Some(true) && now.project != since.project)
            || (!request.runs && !request.mission && request.project != Some(true))
    });
    let timed_out = tokio::time::timeout(limit, ready).await.is_err();
    let version = changes.borrow().clone();
    SyncWaitResponse { version, timed_out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[tokio::test]
    async fn sync_wait_route_returns_a_baseline_and_rejects_malformed_requests() {
        let body = json!({"runs": true, "mission": false, "waitMs": 5000});
        let response = crate::ForgeApi::request("/sync/wait".into(), body.to_string())
            .await
            .unwrap();
        let value: Value = serde_json::from_str(&response).unwrap();
        assert!(!value["version"]["epoch"].as_str().unwrap().is_empty());
        assert_eq!(value["timedOut"], false);
        assert!(
            wait_for_changes(r#"{"runs": "yes", "mission": false, "waitMs": -1}"#)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn sync_wait_catches_changes_on_both_sides_of_subscription_and_filters_domains() {
        let initial = SyncVersion {
            epoch: "first".into(),
            runs: 1,
            mission: 1,
            trace: 1,
            project: Some(0),
        };
        let (tx, _) = watch::channel(initial.clone());
        let query = |since, runs, mission| SyncWaitRequest {
            since: Some(since),
            runs,
            mission,
            project: None,
            wait_ms: 15,
        };
        tx.send_modify(|v| v.project = Some(1));
        let project_query = SyncWaitRequest { project: Some(true), ..query(initial.clone(), false, false) };
        assert!(!wait(tx.subscribe(), project_query).await.timed_out);
        tx.send_modify(|v| v.runs += 1);
        assert!(
            wait(tx.subscribe(), query(initial.clone(), false, true))
                .await
                .timed_out
        );
        let first = wait(tx.subscribe(), query(initial, true, false)).await;
        assert!(!first.timed_out);
        let reader = tx.subscribe();
        tx.send_modify(|v| v.trace += 1);
        let trace = wait(reader, query(first.version, false, true)).await;
        assert!(!trace.timed_out);
        assert_eq!(trace.version.trace, 2);
        let a = tokio::spawn(wait(
            tx.subscribe(),
            query(trace.version.clone(), false, true),
        ));
        let b = tokio::spawn(wait(tx.subscribe(), query(trace.version, false, true)));
        tokio::task::yield_now().await;
        tx.send_modify(|v| v.mission += 1);
        let result = a.await.unwrap();
        assert!(!result.timed_out);
        assert!(!b.await.unwrap().timed_out);
        tx.send_modify(|v| v.epoch = "second".into());
        let restarted = wait(tx.subscribe(), query(result.version, true, false)).await;
        assert!(!restarted.timed_out);
        assert_eq!(restarted.version.epoch, "second");
    }
}
