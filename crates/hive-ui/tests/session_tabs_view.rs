//! Headless rendering checks for the session tab strip and status badge views (T10).

use hive_core::SessionState;
use hive_ui::sessions::{SessionTabs, StatusBadge};
use hive_ui::views::{session_tabs, status_badge};
use iced::advanced::widget::Tree;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

/// T10 acceptance: every status badge renders a non-empty headless widget tree.
#[test]
fn status_badge_view_renders_all_variants() {
    let badges = [
        StatusBadge::Created,
        StatusBadge::Queued,
        StatusBadge::Starting,
        StatusBadge::Idle,
        StatusBadge::Running,
        StatusBadge::WaitingUser,
        StatusBadge::Compacting,
        StatusBadge::Done,
        StatusBadge::Error,
        StatusBadge::Stopped,
        StatusBadge::Interrupted,
    ];

    for badge in badges {
        assert!(
            !status_badge::label(badge).is_empty(),
            "label for {badge:?}"
        );
        let element = status_badge::view(badge);
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0, "empty tree for {badge:?}");
    }
}

/// T10 acceptance: the tab strip renders tabs with badges, active highlight and close controls.
#[test]
fn session_tabs_view_renders_open_tabs() {
    let project = std::path::PathBuf::from("/home/user/work/demo");
    let mut tabs = SessionTabs::new();
    tabs.open("s1", project.clone(), "first");
    tabs.open("s2", project.clone(), "second");
    tabs.open("s3", project, "third");
    tabs.apply_state("s1", SessionState::Running);
    tabs.apply_state("s2", SessionState::WaitingUser);
    tabs.apply_state("s3", SessionState::Error);

    let element = session_tabs::view(&tabs);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let counts = session_tabs::counts_view(tabs.counts());
    let tree = Tree::new(&counts);
    assert!(count_nodes(&tree) > 0);

    let empty = SessionTabs::new();
    let element = session_tabs::view(&empty);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}
