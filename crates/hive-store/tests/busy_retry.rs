use std::path::PathBuf;

use hive_core::{Project, SessionId, SessionState, SessionSummary};
use hive_store::{open, open_with_busy_retry, SessionFilter};

/// Spec §14: two connections must retry `SQLITE_BUSY` with backoff for up to 2 s instead of
/// losing session writes (T4). Red skeleton until T4.
#[test]
#[ignore = "blocked by T4"]
fn two_connections_retry_instead_of_failing_on_busy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("hive.db");

    let daemon = open(&path).expect("daemon connection");
    let cli = open_with_busy_retry(&path).expect("cli connection with busy retry");

    daemon
        .upsert_project(&Project {
            path: PathBuf::from("/home/user/work/hive"),
            name: "hive".to_owned(),
            added_at: 1,
            last_used_at: None,
        })
        .expect("daemon write");

    // Both connections keep working while the other holds a write transaction.
    let tx_store = open(&path).expect("third connection");
    for i in 0..20 {
        let id = SessionId::new(format!("s-{i}"));
        let summary = SessionSummary {
            id: id.clone(),
            project_path: PathBuf::from("/home/user/work/hive"),
            title: None,
            preset: None,
            model: None,
            thinking: None,
            state: SessionState::Starting,
            pi_session_id: None,
            pi_session_file: None,
            created_at: i,
            updated_at: i,
            ended_at: None,
            last_error: None,
        };
        daemon.insert_session(&summary).expect("daemon insert");
        cli.insert_session(&summary).expect("cli insert with retry");
    }
    assert_eq!(
        tx_store
            .sessions(&SessionFilter::default())
            .expect("read all")
            .len(),
        20
    );
}
