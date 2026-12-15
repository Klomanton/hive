use std::fs;
use std::path::PathBuf;

use hive_core::config::Notifications;
use hive_core::{SessionId, SessionState};
use hive_daemon::notify::{
    write_status_file, DaemonInfo, Notification, Notifier, NotifyEvent, StatusCounts, StatusFile,
    StatusSession, StatusSub, StatusSubs, StatusWriter, DEDUP_WINDOW_MS, STATUS_WRITE_INTERVAL_MS,
};
use hive_testkit::fixture_path;
use serde_json::{json, Value};

fn event(session_id: &str, state: SessionState) -> NotifyEvent {
    NotifyEvent {
        session_id: SessionId::new(session_id),
        project: "salistica".to_owned(),
        title: Some("Фикс ПВЗ".to_owned()),
        state,
        orchestrated: false,
        orchestration_id: None,
        launched_from_ui: false,
    }
}

fn default_notifier() -> Notifier {
    Notifier::new(Notifications::default())
}

fn sample_status() -> StatusFile {
    StatusFile {
        updated_at: 1_765_000_000,
        daemon: DaemonInfo {
            pid: 12_345,
            version: "0.1.0".to_owned(),
        },
        counts: StatusCounts {
            running: 2,
            waiting: 1,
            error: 0,
            queued: 0,
        },
        sessions: vec![
            StatusSession {
                id: SessionId::new("s-wait"),
                project: "salistica".to_owned(),
                title: "Фикс ПВЗ".to_owned(),
                state: SessionState::WaitingUser,
                since: 1_764_999_990,
            },
            StatusSession {
                id: SessionId::new("s-run"),
                project: "salistica".to_owned(),
                title: "Прогон тестов".to_owned(),
                state: SessionState::Running,
                since: 1_764_999_995,
            },
        ],
        subs: StatusSubs {
            active: Some(StatusSub {
                provider: "opencode-go".to_owned(),
                model: "deepseek-v4.1-flash".to_owned(),
            }),
            fallback: Some(StatusSub {
                provider: "qwen-token-plan-individual".to_owned(),
                model: "deepseek-v4.1-flash-1017".to_owned(),
            }),
            checked_at: 1_764_999_000,
        },
    }
}

fn dir_entries(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .expect("read directory")
        .map(|entry| {
            entry
                .expect("directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// Spec §11: at most one notification per (session_id, state) within 30 s.
#[test]
#[ignore = "blocked by T13"]
fn dedup_suppresses_within_window_and_allows_after() {
    let mut notifier = default_notifier();
    let waiting = event("s1", SessionState::WaitingUser);

    let first: Option<Notification> = notifier.on_state_change(&waiting, 1_000);
    assert!(first.is_some());
    assert!(notifier
        .on_state_change(&waiting, 1_000 + DEDUP_WINDOW_MS - 1)
        .is_none());
    assert!(notifier
        .on_state_change(&waiting, 1_000 + DEDUP_WINDOW_MS)
        .is_some());
}

/// Spec §11: dedup is keyed by (session_id, state), so other states and sessions notify.
#[test]
#[ignore = "blocked by T13"]
fn dedup_does_not_suppress_different_state_or_session() {
    let mut notifier = default_notifier();

    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());

    let mut done = event("s1", SessionState::Done);
    done.launched_from_ui = true;
    assert!(notifier.on_state_change(&done, 1_001).is_some());

    assert!(notifier
        .on_state_change(&event("s2", SessionState::WaitingUser), 1_002)
        .is_some());
}

/// Spec §11: no notification for the active tab while the window is focused.
#[test]
#[ignore = "blocked by T13"]
fn focus_suppresses_notification_for_active_session() {
    let mut notifier = default_notifier();
    notifier.set_ui_focus(true, Some(SessionId::new("s1")));

    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_none());
}

/// Spec §11: another active tab or an unfocused window still notifies.
#[test]
#[ignore = "blocked by T13"]
fn focus_allows_other_tab_and_unfocused_window() {
    let mut notifier = default_notifier();
    notifier.set_ui_focus(true, Some(SessionId::new("s2")));
    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());

    let mut unfocused_notifier = default_notifier();
    unfocused_notifier.set_ui_focus(false, Some(SessionId::new("s1")));
    assert!(unfocused_notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());
}

/// Spec §11: with only_when_unfocused=false even the focused active tab notifies.
#[test]
#[ignore = "blocked by T13"]
fn only_when_unfocused_false_notifies_focused_active_session() {
    let mut notifier = Notifier::new(Notifications {
        only_when_unfocused: false,
        ..Default::default()
    });
    notifier.set_ui_focus(true, Some(SessionId::new("s1")));

    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());
}

/// Spec §11: enabled=false disables all notifications.
#[test]
#[ignore = "blocked by T13"]
fn disabled_notifications_emit_nothing() {
    let mut notifier = Notifier::new(Notifications {
        enabled: false,
        ..Default::default()
    });

    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_none());
    let mut done = event("s1", SessionState::Done);
    done.launched_from_ui = true;
    assert!(notifier.on_state_change(&done, 1_001).is_none());
}

/// Spec §11: states not listed in config.on are ignored.
#[test]
#[ignore = "blocked by T13"]
fn state_not_in_config_on_emits_nothing() {
    let mut notifier = Notifier::new(Notifications {
        on: vec!["waiting_user".to_owned()],
        ..Default::default()
    });

    assert!(notifier
        .on_state_change(&event("s1", SessionState::Error), 1_000)
        .is_none());
    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_001)
        .is_some());
}

/// Spec §11: config.on matching is case-insensitive on the snake_case state name.
#[test]
#[ignore = "blocked by T13"]
fn config_on_matches_case_insensitively() {
    let mut notifier = Notifier::new(Notifications {
        on: vec!["WAITING_USER".to_owned()],
        ..Default::default()
    });

    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());
}

/// Spec §8.3 / §11: default config.on covers waiting_user, done and error.
#[test]
#[ignore = "blocked by T13"]
fn default_config_on_includes_waiting_done_error() {
    let config = Notifications::default();
    for state in ["waiting_user", "done", "error"] {
        assert!(
            config
                .on
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(state)),
            "default notifications.on must include {state}"
        );
    }

    let mut notifier = Notifier::new(config);
    assert!(notifier
        .on_state_change(&event("s1", SessionState::WaitingUser), 1_000)
        .is_some());
    let mut done = event("s2", SessionState::Done);
    done.launched_from_ui = true;
    assert!(notifier.on_state_change(&done, 1_000).is_some());
    assert!(notifier
        .on_state_change(&event("s3", SessionState::Error), 1_000)
        .is_some());
}

/// Spec §11: pipeline step `done` events with the same orchestration id collapse into one.
#[test]
#[ignore = "blocked by T13"]
fn orchestrated_done_aggregates_to_one_notification() {
    let mut notifier = default_notifier();

    let mut step1 = event("s-step-1", SessionState::Done);
    step1.orchestrated = true;
    step1.orchestration_id = Some("run-1".to_owned());
    let mut step2 = event("s-step-2", SessionState::Done);
    step2.orchestrated = true;
    step2.orchestration_id = Some("run-1".to_owned());

    assert!(notifier.on_state_change(&step1, 1_000).is_some());
    assert!(notifier.on_state_change(&step2, 1_001).is_none());

    notifier.finish_orchestration("run-1");
    assert!(notifier.on_state_change(&step2, 1_002).is_some());
}

/// Spec §11: `done` notifies only for UI-launched sessions; non-orchestrated steps stay quiet.
#[test]
#[ignore = "blocked by T13"]
fn non_orchestrated_done_requires_ui_launch() {
    let mut notifier = default_notifier();

    assert!(notifier
        .on_state_change(&event("s-pipeline", SessionState::Done), 1_000)
        .is_none());

    let mut ui_launched = event("s-ui", SessionState::Done);
    ui_launched.launched_from_ui = true;
    assert!(notifier.on_state_change(&ui_launched, 1_001).is_some());
}

/// Spec §11: status.json has the exact schema, types and snake_case states.
#[test]
fn status_file_serializes_with_exact_spec_schema() {
    let value = serde_json::to_value(sample_status()).expect("serialize status file");

    let expected = json!({
        "updated_at": 1_765_000_000i64,
        "daemon": {"pid": 12_345u32, "version": "0.1.0"},
        "counts": {"running": 2u64, "waiting": 1u64, "error": 0u64, "queued": 0u64},
        "sessions": [
            {
                "id": "s-wait",
                "project": "salistica",
                "title": "Фикс ПВЗ",
                "state": "waiting_user",
                "since": 1_764_999_990i64
            },
            {
                "id": "s-run",
                "project": "salistica",
                "title": "Прогон тестов",
                "state": "running",
                "since": 1_764_999_995i64
            }
        ],
        "subs": {
            "active": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
            "fallback": {
                "provider": "qwen-token-plan-individual",
                "model": "deepseek-v4.1-flash-1017"
            },
            "checked_at": 1_764_999_000i64
        }
    });
    assert_eq!(value, expected);
    assert_eq!(value["sessions"][0]["state"], json!("waiting_user"));
    assert_eq!(value["sessions"][1]["state"], json!("running"));
}

/// Spec §11: the shared bar fixture deserializes and round-trips to the same JSON value.
#[test]
fn status_fixture_deserializes_and_round_trips() {
    let path = fixture_path("bar/status.json");
    let raw = fs::read_to_string(&path).expect("read bar status fixture");
    let fixture: Value = serde_json::from_str(&raw).expect("parse fixture as JSON");
    let parsed: StatusFile = serde_json::from_value(fixture.clone()).expect("deserialize fixture");

    let round_trip = serde_json::to_value(&parsed).expect("serialize parsed fixture");
    assert_eq!(round_trip, fixture);

    assert_eq!(parsed.counts.running, 2);
    assert_eq!(parsed.counts.waiting, 1);
    assert_eq!(parsed.counts.error, 0);
    assert_eq!(parsed.counts.queued, 0);
    assert!(parsed
        .sessions
        .iter()
        .any(|session| session.state == SessionState::WaitingUser));
    assert!(parsed
        .sessions
        .iter()
        .any(|session| session.state == SessionState::Running));
    assert_eq!(parsed.sessions[0].state.as_str(), "waiting_user");
}

/// Spec §11: status.json is written atomically and leaves no temporary files behind.
#[test]
#[ignore = "blocked by T13"]
fn write_status_file_is_atomic_and_leaves_no_temp_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("status.json");
    let status = sample_status();

    write_status_file(&path, &status).expect("write status file");

    let raw = fs::read_to_string(&path).expect("read written status file");
    let parsed: StatusFile = serde_json::from_str(&raw).expect("parse written status file");
    assert_eq!(parsed, status);
    assert_eq!(dir_entries(dir.path()), vec!["status.json".to_owned()]);
}

/// Spec §11: StatusWriter writes at most once per second and replaces the file completely.
#[test]
#[ignore = "blocked by T13"]
fn status_writer_throttles_and_replaces_content() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("status.json");
    let mut writer = StatusWriter::new(path.clone());
    let first = sample_status();

    assert!(writer.maybe_write(1_000, &first).expect("write at t=1000"));
    let first_bytes = fs::read(&path).expect("read first write");
    let first_mtime = fs::metadata(&path)
        .expect("metadata after first write")
        .modified()
        .expect("mtime after first write");

    let second = StatusFile {
        updated_at: 1_765_000_100,
        counts: StatusCounts {
            running: 0,
            waiting: 0,
            error: 0,
            queued: 0,
        },
        sessions: Vec::new(),
        ..first.clone()
    };

    let half_interval = 1_000 + STATUS_WRITE_INTERVAL_MS / 2;
    assert!(!writer
        .maybe_write(half_interval, &second)
        .expect("throttled write"));
    assert_eq!(fs::read(&path).expect("read after skip"), first_bytes);
    assert_eq!(
        fs::metadata(&path)
            .expect("metadata after skip")
            .modified()
            .expect("mtime after skip"),
        first_mtime
    );

    let next_interval = 1_000 + STATUS_WRITE_INTERVAL_MS;
    assert!(writer
        .maybe_write(next_interval, &second)
        .expect("write at t=2000"));
    let bytes = fs::read(&path).expect("read second write");
    assert_ne!(bytes, first_bytes);
    let parsed: StatusFile = serde_json::from_slice(&bytes).expect("parse second write");
    assert_eq!(parsed, second);
    let text = String::from_utf8(bytes).expect("utf8 status file");
    assert!(!text.contains("waiting_user"));
    assert_eq!(dir_entries(dir.path()), vec!["status.json".to_owned()]);
}
