use std::path::PathBuf;
use std::str::FromStr;

use hive_core::{is_auto_session_title, Project, SessionId, SessionState, SessionSummary};

#[test]
fn project_round_trips_through_json() {
    let project = Project {
        path: PathBuf::from("/home/user/work/salistica"),
        name: "salistica".to_owned(),
        added_at: 1_765_000_000,
        last_used_at: Some(1_765_000_100),
    };
    let json = serde_json::to_string(&project).expect("serialize");
    assert!(json.contains("\"/home/user/work/salistica\""));
    let back: Project = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, project);
}

#[test]
fn session_state_serde_is_lowercase() {
    let cases = [
        (SessionState::Created, "\"created\""),
        (SessionState::Queued, "\"queued\""),
        (SessionState::Starting, "\"starting\""),
        (SessionState::Idle, "\"idle\""),
        (SessionState::Running, "\"running\""),
        (SessionState::WaitingUser, "\"waiting_user\""),
        (SessionState::Compacting, "\"compacting\""),
        (SessionState::Done, "\"done\""),
        (SessionState::Error, "\"error\""),
        (SessionState::Stopped, "\"stopped\""),
        (SessionState::Interrupted, "\"interrupted\""),
    ];
    for (state, wire) in cases {
        assert_eq!(serde_json::to_string(&state).unwrap(), wire);
        let parsed: SessionState = serde_json::from_str(wire).unwrap();
        assert_eq!(parsed, state);
        assert_eq!(SessionState::from_str(state.as_str()).unwrap(), state);
    }
}

#[test]
fn session_summary_round_trips_through_json() {
    let summary = SessionSummary {
        id: SessionId::new("2f1c3b4a-0000-4000-8000-000000000001"),
        project_path: PathBuf::from("/home/user/work/hive"),
        title: Some("Fix PVZ".to_owned()),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state: SessionState::WaitingUser,
        pi_session_id: Some("2f1c3b4a-0000-4000-8000-000000000001".to_owned()),
        pi_session_file: Some(PathBuf::from("/home/user/.pi/agent/sessions/s.jsonl")),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: None,
    };
    let json = serde_json::to_string(&summary).expect("serialize");
    assert!(json.contains("\"waiting_user\""));
    let back: SessionSummary = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, summary);
}

#[test]
fn is_auto_session_title_matches_gui_placeholders_and_rejects_custom_titles() {
    for title in [
        None,
        Some(""),
        Some("   "),
        Some("Session 1"),
        Some("Session 42"),
        Some("  Сессия 12  "),
    ] {
        assert!(
            is_auto_session_title(title),
            "expected auto title: {title:?}"
        );
    }
    for title in [
        "Session",
        "Session x",
        "Session 7 extra",
        "Fix login",
        "Сессия",
        "7",
    ] {
        assert!(
            !is_auto_session_title(Some(title)),
            "expected custom title: {title:?}"
        );
    }
}
