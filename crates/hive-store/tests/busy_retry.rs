use std::path::PathBuf;

use hive_core::{Project, SessionId, SessionState, SessionSummary};
use hive_store::{open, open_with_busy_retry, SessionFilter};

/// Spec §14: two connections must retry `SQLITE_BUSY` with backoff for up to 2 s instead of
/// losing session writes (T4). Red skeleton until T4.
#[test]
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
        let mut cli_summary = summary;
        cli_summary.id = SessionId::new(format!("c-{i}"));
        cli.insert_session(&cli_summary)
            .expect("cli insert with retry");
    }
    assert_eq!(
        tx_store
            .sessions(&SessionFilter::default())
            .expect("read all")
            .len(),
        40
    );
}

/// Spec §14: concurrent writers on separate connections serialize instead of failing.
#[test]
fn concurrent_writers_do_not_lose_sessions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("hive.db");
    let init = open_with_busy_retry(&path).expect("init");
    init.upsert_project(&Project {
        path: PathBuf::from("/home/user/work/hive"),
        name: "hive".to_owned(),
        added_at: 1,
        last_used_at: None,
    })
    .expect("project");
    drop(init);

    let mut handles = Vec::new();
    for writer in 0..2 {
        let path = path.clone();
        handles.push(std::thread::spawn(move || {
            let store = open_with_busy_retry(&path).expect("writer connection");
            for i in 0..50 {
                store
                    .insert_session(&SessionSummary {
                        id: SessionId::new(format!("w{writer}-{i}")),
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
                    })
                    .expect("concurrent insert");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("writer thread");
    }

    let reader = open(&path).expect("reader");
    assert_eq!(
        reader
            .sessions(&SessionFilter::default())
            .expect("read all")
            .len(),
        100
    );
}
