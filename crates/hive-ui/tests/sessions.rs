use std::path::PathBuf;

use hive_core::SessionState;
use hive_ui::sessions::{ProjectSessions, SessionTabs, StatusBadge, StatusCounts};

/// UC-3: three sessions of the same project can be alive simultaneously and are grouped by
/// project. Red skeleton.
#[test]
fn three_sessions_in_same_project_live_at_once() {
    let project = PathBuf::from("/home/user/work/demo");
    let other = PathBuf::from("/home/user/work/other");
    let mut sessions = ProjectSessions::new();

    sessions.open("s1", project.clone(), "first");
    sessions.open("s2", project.clone(), "second");
    sessions.open("s3", project.clone(), "third");
    sessions.open("s4", other.clone(), "fourth");

    assert_eq!(sessions.sessions_for(&project).len(), 3);
    assert_eq!(sessions.sessions_for(&other).len(), 1);
    assert_eq!(sessions.project_count(), 2);
}

/// T10: switching the active tab updates the active session. Red skeleton.
#[test]
fn switching_active_tab_updates_active_session() {
    let project = PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project.clone(), "first");
    tabs.open("s2", project.clone(), "second");
    tabs.open("s3", project, "third");
    assert_eq!(tabs.tabs().len(), 3);

    tabs.activate("s1");
    assert_eq!(tabs.active(), Some("s1"));
    tabs.activate("s3");
    assert_eq!(tabs.active(), Some("s3"));
}

/// Spec §7: state updates change the display badge, with waiting_user distinct from running.
/// Red skeleton.
#[test]
fn state_updates_change_badges() {
    let project = PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project, "first");

    tabs.apply_state("s1", SessionState::Running);
    assert_eq!(tabs.tabs()[0].badge, StatusBadge::Running);
    assert_eq!(
        StatusBadge::from_state(SessionState::Running),
        StatusBadge::Running
    );

    tabs.apply_state("s1", SessionState::WaitingUser);
    assert_eq!(tabs.tabs()[0].badge, StatusBadge::WaitingUser);
    assert_eq!(
        StatusBadge::from(SessionState::WaitingUser),
        StatusBadge::WaitingUser
    );
    assert_ne!(StatusBadge::WaitingUser, StatusBadge::Running);

    tabs.apply_state("s1", SessionState::Queued);
    assert_eq!(tabs.tabs()[0].badge, StatusBadge::Queued);
}

/// UC-3 and spec §11: status counters match running/waiting/error/queued tabs. Red skeleton.
#[test]
fn counts_match_running_waiting_error_and_queued_states() {
    let project = PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project.clone(), "one");
    tabs.open("s2", project.clone(), "two");
    tabs.open("s3", project.clone(), "three");
    tabs.open("s4", project.clone(), "four");
    tabs.open("s5", project, "five");

    tabs.apply_state("s1", SessionState::Running);
    tabs.apply_state("s2", SessionState::Running);
    tabs.apply_state("s3", SessionState::WaitingUser);
    tabs.apply_state("s4", SessionState::Error);
    tabs.apply_state("s5", SessionState::Queued);

    assert_eq!(
        tabs.counts(),
        StatusCounts {
            running: 2,
            waiting: 1,
            error: 1,
            queued: 1,
        }
    );
    assert_eq!(tabs.counts().running, 2);
    assert_eq!(tabs.counts().waiting, 1);
}

/// T10: closing a tab removes it and keeps a remaining tab active. Red skeleton.
#[test]
fn closed_tab_is_removed() {
    let project = PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project.clone(), "one");
    tabs.open("s2", project, "two");
    tabs.activate("s2");

    tabs.close("s2");
    assert_eq!(tabs.tabs().len(), 1);
    assert_eq!(tabs.tabs()[0].id, "s1");
    assert_eq!(tabs.active(), Some("s1"));
}

#[test]
fn reorder_places_saved_order_first_and_keeps_unknown_tabs_stable() {
    let project = PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project.clone(), "one");
    tabs.open("s2", project.clone(), "two");
    tabs.open("s3", project.clone(), "three");
    tabs.open("s4", project, "four");
    tabs.activate("s2");

    tabs.reorder(&["s3".to_owned(), "ghost".to_owned(), "s1".to_owned()]);

    let ids: Vec<&str> = tabs.tabs().iter().map(|tab| tab.id.as_str()).collect();
    assert_eq!(ids, vec!["s3", "s1", "s2", "s4"]);
    assert_eq!(tabs.active(), Some("s2"));
}
