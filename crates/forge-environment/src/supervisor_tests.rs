    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("forge-env-sup-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn runs_command_and_cleans_journal() {
        let dir = temp_dir("run");
        let sup = ProcessSupervisor::new(Some(dir.clone()));
        let spec = ProcessSpec::new("sh", vec!["-c".into(), "echo hello".into()], dir.clone(), 5);
        let out = sup.run(spec).await.unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("hello"));
        let journal = dir.join("process-journal");
        let count = std::fs::read_dir(&journal).map(|d| d.count()).unwrap_or(0);
        assert_eq!(count, 0, "journal should be empty after completion");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn timeout_kills_process_group_and_reaps() {
        let dir = temp_dir("timeout");
        let sup = ProcessSupervisor::new(Some(dir.clone()));
        let spec = ProcessSpec::new("sh", vec!["-c".into(), "sleep 30 & wait".into()], dir.clone(), 1);
        let err = sup.run(spec).await.unwrap_err();
        match err {
            ProcessError::Timeout { pid, .. } => {
                let pid = pid.expect("pid");
                // direct process should be gone after the group kill/reap
                assert!(start_token_sync(pid).is_none(), "child pid {pid} should be terminated");
            }
            other => panic!("expected timeout, got {other}"),
        }
        let journal = dir.join("process-journal");
        let count = std::fs::read_dir(&journal).map(|d| d.count()).unwrap_or(0);
        assert_eq!(count, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reconcile_kills_matching_journaled_process_and_ignores_mismatch() {
        use std::os::unix::process::CommandExt;
        let dir = temp_dir("reconcile");
        let sup = ProcessSupervisor::new(Some(dir.clone()));
        let journal = dir.join("process-journal");
        std::fs::create_dir_all(&journal).unwrap();

        let mut child = std::process::Command::new("sh");
        child.args(["-c", "sleep 30"]).process_group(0).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = child.spawn().unwrap();
        let pid = child.id();
        std::thread::sleep(Duration::from_millis(150));
        let token = start_token_sync(pid).unwrap_or_default();
        if token.is_empty() {
            let _ = child.kill();
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let record = ProcessRecord {
            id: "rec-match".into(),
            run_id: Some("run-1".into()),
            task_id: None,
            session_id: None,
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: dir.to_string_lossy().into_owned(),
            pid,
            pgid: pid,
            start_token: token.clone(),
            started_at_ms: 0,
            state: "running".into(),
        };
        std::fs::write(journal.join("match.json"), serde_json::to_string(&record).unwrap()).unwrap();

        // Unrelated live process with a different start identity must not be killed.
        let mut other = std::process::Command::new("sh");
        other.args(["-c", "sleep 30"]).process_group(0).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut other = other.spawn().unwrap();
        let other_pid = other.id();
        std::thread::sleep(Duration::from_millis(100));
        let mut wrong = record.clone();
        wrong.id = "rec-wrong".into();
        wrong.pid = other_pid;
        wrong.pgid = other_pid;
        wrong.start_token = "a-totally-different-start-time".into();
        std::fs::write(journal.join("wrong.json"), serde_json::to_string(&wrong).unwrap()).unwrap();

        let report = sup.reconcile();
        assert_eq!(report.terminated, 1, "{report:?}");
        assert_eq!(report.unknown, 1, "{report:?}");
        std::thread::sleep(Duration::from_millis(150));
        let _ = child.wait();
        assert!(start_token_sync(pid).is_none(), "matching process should be gone");
        assert!(start_token_sync(other_pid).is_some(), "mismatched process must survive");
        assert!(!journal.join("match.json").exists());
        assert!(journal.join("wrong.json").exists());
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn in_memory_supervisor_reconciles_nothing() {
        let report = ProcessSupervisor::in_memory().reconcile();
        assert_eq!(report.checked, 0);
        assert_eq!(report.terminated, 0);
    }
