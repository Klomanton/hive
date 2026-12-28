//! Wave U2a frame tests: sidebar filter, topbar navigation, status bar daemon indicator and
//! the frame constants/style helpers.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::Config;
use hive_ui::app::{
    App, AppPage, Message, CONTEXT_PANEL_MIN_WINDOW_WIDTH, CONTEXT_PANEL_WIDTH,
    SESSION_HEADER_HEIGHT, SIDEBAR_WIDTH, STATUS_BAR_HEIGHT, TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT,
    WORKSPACE_CHROME,
};
use hive_ui::i18n;
use hive_ui::sessions::{ProjectSessions, StatusBadge};
use hive_ui::style;
use hive_ui::theme::{theme, Appearance};
use hive_ui::views::{projects as projects_view, status_badge, status_bar, topbar};
use iced::advanced::widget::Tree;
use iced::widget::button;
use iced::{Background, Color};

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn render_nodes(element: iced::Element<'_, Message>) -> usize {
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn config_with_root(root: &Path) -> Config {
    Config {
        general: General {
            project_roots: vec![root.display().to_string()],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn git_repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
}

fn bg_color(background: Option<Background>) -> iced::Color {
    match background {
        Some(Background::Color(color)) => color,
        other => panic!("expected color background, got {other:?}"),
    }
}

fn linear_channel(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: Color) -> f32 {
    0.2126 * linear_channel(color.r)
        + 0.7152 * linear_channel(color.g)
        + 0.0722 * linear_channel(color.b)
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let a = relative_luminance(first);
    let b = relative_luminance(second);
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

fn composite_over(foreground: Color, background: Color) -> Color {
    let alpha = foreground.a;
    let rest = 1.0 - alpha;
    Color {
        r: foreground.r * alpha + background.r * rest,
        g: foreground.g * alpha + background.g * rest,
        b: foreground.b * alpha + background.b * rest,
        a: 1.0,
    }
}

const STATUS_BADGES: [StatusBadge; 11] = [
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

#[test]
fn frame_constants_match_u2a_layout() {
    assert_eq!(SIDEBAR_WIDTH, 280.0);
    assert_eq!(TOOLBAR_HEIGHT, 46.0);
    assert_eq!(TAB_STRIP_HEIGHT, 37.0);
    assert_eq!(STATUS_BAR_HEIGHT, 28.0);
    assert_eq!(WORKSPACE_CHROME, 0.0);
    assert_eq!(SESSION_HEADER_HEIGHT, 50.0);
    assert_eq!(CONTEXT_PANEL_WIDTH, 312.0);
    assert_eq!(CONTEXT_PANEL_MIN_WINDOW_WIDTH, 1100.0);
}

#[test]
fn sidebar_filter_hides_non_matching_projects_and_sessions() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let beta = git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));

    let mut sessions = ProjectSessions::new();
    sessions.open("s1", alpha.clone(), "Fix login");
    sessions.open("s2", alpha.clone(), "Update docs");
    sessions.open("s3", beta.clone(), "Billing report");

    let projects = app.projects();
    let selected = app.selected_project();

    let all = projects_view::filter_sidebar(projects, selected, Some(&sessions), "");
    assert_eq!(all.empty_message, None);
    assert_eq!(all.groups.len(), 2);
    let alpha_group = all
        .groups
        .iter()
        .find(|group| group.path == alpha)
        .expect("alpha group");
    assert_eq!(alpha_group.display_name, "alpha");
    assert_eq!(
        alpha_group
            .sessions
            .iter()
            .map(|tab| tab.id.as_str())
            .collect::<Vec<_>>(),
        vec!["s1", "s2"]
    );
    let beta_group = all
        .groups
        .iter()
        .find(|group| group.path == beta)
        .expect("beta group");
    assert_eq!(
        beta_group
            .sessions
            .iter()
            .map(|tab| tab.id.as_str())
            .collect::<Vec<_>>(),
        vec!["s3"]
    );

    let beta_only = projects_view::filter_sidebar(projects, selected, Some(&sessions), "billing");
    assert_eq!(beta_only.empty_message, None);
    assert_eq!(beta_only.groups.len(), 1);
    assert_eq!(beta_only.groups[0].path, beta);
    assert_eq!(
        beta_only.groups[0]
            .sessions
            .iter()
            .map(|tab| tab.id.as_str())
            .collect::<Vec<_>>(),
        vec!["s3"]
    );

    let alpha_project = projects_view::filter_sidebar(projects, selected, Some(&sessions), "ALPHA");
    assert_eq!(alpha_project.empty_message, None);
    assert_eq!(alpha_project.groups.len(), 1);
    assert_eq!(alpha_project.groups[0].path, alpha);
    assert_eq!(
        alpha_project.groups[0].sessions.len(),
        2,
        "matching project name keeps all of its sessions"
    );

    let docs_session = projects_view::filter_sidebar(projects, selected, Some(&sessions), "docs");
    assert_eq!(docs_session.empty_message, None);
    assert_eq!(docs_session.groups.len(), 1);
    assert_eq!(docs_session.groups[0].path, alpha);
    assert_eq!(
        docs_session.groups[0]
            .sessions
            .iter()
            .map(|tab| tab.id.as_str())
            .collect::<Vec<_>>(),
        vec!["s2"]
    );

    let nothing = projects_view::filter_sidebar(
        projects,
        selected,
        Some(&sessions),
        "no-such-project-or-session",
    );
    assert!(nothing.groups.is_empty());
    assert_eq!(nothing.empty_message, Some(i18n::sidebar_no_matches()));
    assert_ne!(nothing.empty_message, Some(i18n::empty_no_projects()));

    let all_nodes = render_nodes(projects_view::view_full(
        app.projects(),
        app.selected_project(),
        Some(&sessions),
        Some("s1"),
        "",
    ));
    let beta_nodes = render_nodes(projects_view::view_full(
        app.projects(),
        app.selected_project(),
        Some(&sessions),
        Some("s1"),
        "billing",
    ));
    let alpha_nodes = render_nodes(projects_view::view_full(
        app.projects(),
        app.selected_project(),
        Some(&sessions),
        Some("s1"),
        "ALPHA",
    ));
    let docs_nodes = render_nodes(projects_view::view_full(
        app.projects(),
        app.selected_project(),
        Some(&sessions),
        Some("s1"),
        "docs",
    ));
    let nothing_nodes = render_nodes(projects_view::view_full(
        app.projects(),
        app.selected_project(),
        Some(&sessions),
        Some("s1"),
        "no-such-project-or-session",
    ));

    assert!(
        beta_nodes < all_nodes,
        "filter must hide alpha project and its sessions"
    );
    assert!(
        docs_nodes < alpha_nodes,
        "session filter must hide other alpha sessions"
    );
    assert!(
        alpha_nodes < all_nodes,
        "project filter must hide beta project"
    );
    assert!(
        nothing_nodes < beta_nodes,
        "no-match filter shows only the empty card"
    );
    assert!(nothing_nodes > 0);

    let _ = app.update(Message::SidebarSearchChanged("billing".to_owned()));
    assert_eq!(app.sidebar_filter(), "billing");
    assert!(render_nodes(app.view()) > 0);

    let _ = app.update(Message::SidebarSearchChanged("nothing-matches".to_owned()));
    assert_eq!(app.sidebar_filter(), "nothing-matches");
    assert!(render_nodes(app.view()) > 0);

    let _ = app.update(Message::SidebarSearchChanged(String::new()));
    assert_eq!(app.sidebar_filter(), "");
    assert!(render_nodes(app.view()) > 0);
}

#[test]
fn topbar_navigation_switches_pages_and_renders() {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    assert_eq!(app.page(), AppPage::Workspace);
    for page in [
        AppPage::Workspace,
        AppPage::History,
        AppPage::Subs,
        AppPage::Modules,
        AppPage::Terminal,
    ] {
        assert!(render_nodes(topbar::view(page, false, None)) > 0);
        assert!(render_nodes(topbar::view(page, true, None)) > 0);
    }

    for (open, expected) in [
        (Message::OpenHistory, AppPage::History),
        (Message::OpenSubs, AppPage::Subs),
        (Message::OpenModules, AppPage::Modules),
        (Message::OpenTerminal, AppPage::Terminal),
    ] {
        let _ = app.update(open);
        assert_eq!(app.page(), expected);
        assert!(render_nodes(app.view()) > 0);
        let _ = app.update(Message::OpenWorkspace);
        assert_eq!(app.page(), AppPage::Workspace);
    }

    let _ = app.update(Message::OpenTerminal);
    assert_eq!(app.page(), AppPage::Terminal);
    let _ = app.update(Message::CloseTerminal);
    assert_eq!(app.page(), AppPage::Workspace);
    assert!(render_nodes(app.view()) > 0);
}

#[test]
fn status_bar_shows_daemon_running_and_local_mode() {
    assert_eq!(status_bar::daemon_label(true), i18n::daemon_running());
    assert_eq!(status_bar::daemon_label(false), i18n::daemon_local());
    assert_ne!(
        status_bar::daemon_label(true),
        status_bar::daemon_label(false)
    );
    assert!(render_nodes(status_bar::view(true)) > 0);
    assert!(render_nodes(status_bar::view(false)) > 0);

    let dark = theme(Appearance::Dark);
    let light = theme(Appearance::Light);
    let connected_dark = style::status_dot(true)(&dark);
    let local_dark = style::status_dot(false)(&dark);
    assert_eq!(bg_color(connected_dark.background), style::DARK.success);
    assert_eq!(bg_color(local_dark.background), style::DARK.disabled);
    let connected_light = style::status_dot(true)(&light);
    let local_light = style::status_dot(false)(&light);
    assert_eq!(bg_color(connected_light.background), style::LIGHT.success);
    assert_eq!(bg_color(local_light.background), style::LIGHT.disabled);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let app = App::local(config);
    assert!(!app.daemon_connected());
    assert!(render_nodes(app.view()) > 0);
}

#[test]
fn status_badge_colors_follow_active_theme_tokens() {
    let dark = theme(Appearance::Dark);
    let light = theme(Appearance::Light);
    for badge in STATUS_BADGES {
        let (expected_dark, expected_light) = match badge {
            StatusBadge::Created | StatusBadge::Idle | StatusBadge::Stopped => {
                (style::DARK.disabled, style::LIGHT.disabled)
            }
            StatusBadge::Queued | StatusBadge::Starting | StatusBadge::WaitingUser => {
                (style::DARK.info, style::LIGHT.info)
            }
            StatusBadge::Running => (style::DARK.warning, style::LIGHT.warning),
            StatusBadge::Compacting => (style::DARK.violet, style::LIGHT.violet),
            StatusBadge::Done => (style::DARK.success, style::LIGHT.success),
            StatusBadge::Error => (style::DARK.danger, style::LIGHT.danger),
            StatusBadge::Interrupted => (style::DARK.primary, style::LIGHT.primary),
        };
        assert_eq!(
            status_badge::color_for(&dark, badge),
            expected_dark,
            "dark color for {badge:?}"
        );
        assert_eq!(
            status_badge::color_for(&light, badge),
            expected_light,
            "light color for {badge:?}"
        );
    }
    assert_ne!(
        status_badge::color_for(&light, StatusBadge::WaitingUser),
        status_badge::color_for(&light, StatusBadge::Running),
        "waiting_user must stay visually distinct from running"
    );
}

#[test]
fn status_dots_have_accessible_contrast_in_both_themes() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        let active = theme(appearance);
        let tokens = style::tokens(&active);
        for badge in STATUS_BADGES {
            let dot = status_badge::dot(badge)(&active);
            let color = bg_color(dot.background);
            let sidebar_ratio = contrast_ratio(color, tokens.sidebar);
            let bg_ratio = contrast_ratio(color, tokens.bg);
            assert!(
                sidebar_ratio >= 3.0,
                "{appearance:?} {badge:?} dot {color:?} vs sidebar contrast {sidebar_ratio:.2} < 3.0"
            );
            assert!(
                bg_ratio >= 3.0,
                "{appearance:?} {badge:?} dot {color:?} vs bg contrast {bg_ratio:.2} < 3.0"
            );
        }
    }
}

/// Asserts 4.5:1 contrast for a status pill over every surface it can be drawn on.
fn assert_pill_contrast(appearance: Appearance, badge: StatusBadge) {
    let active = theme(appearance);
    let tokens = style::tokens(&active);
    let pill = status_badge::pill(badge)(&active);
    let text = pill
        .text_color
        .expect("status pill always resolves a text color");
    let tint = bg_color(pill.background);
    let semantic = status_badge::color_for(&active, badge);
    assert!((tint.a - 0.16).abs() < 0.001);
    assert!((tint.r - semantic.r).abs() < 0.001);
    assert!((tint.g - semantic.g).abs() < 0.001);
    assert!((tint.b - semantic.b).abs() < 0.001);
    for (name, background) in [
        ("surface", tokens.surface),
        ("raised", tokens.raised),
        ("popover", tokens.popover),
        ("bg", tokens.bg),
    ] {
        let composited = composite_over(tint, background);
        let tinted_ratio = contrast_ratio(text, composited);
        let bare_ratio = contrast_ratio(text, background);
        assert!(
            tinted_ratio >= 4.5,
            "{appearance:?} {badge:?} pill text contrast {tinted_ratio:.2} against tinted {name} < 4.5"
        );
        assert!(
            bare_ratio >= 4.5,
            "{appearance:?} {badge:?} pill text contrast {bare_ratio:.2} against {name} < 4.5"
        );
    }
}

#[test]
fn status_pills_meet_text_contrast_in_light_theme() {
    for badge in STATUS_BADGES {
        assert_pill_contrast(Appearance::Light, badge);
    }
}

#[test]
fn status_pills_meet_text_contrast_in_both_themes() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        for badge in STATUS_BADGES {
            assert_pill_contrast(appearance, badge);
        }
    }
}

#[test]
fn u2a_style_helpers_follow_dark_and_light_tokens() {
    let dark = theme(Appearance::Dark);
    let light = theme(Appearance::Light);

    let active = style::nav_tab(true)(&dark, button::Status::Active);
    assert_eq!(bg_color(active.background), style::DARK.raised);
    assert_eq!(active.text_color, style::DARK.fg);
    let inactive = style::nav_tab(false)(&dark, button::Status::Active);
    assert_eq!(inactive.background, None);
    assert_eq!(inactive.text_color, style::DARK.fg_secondary);
    let hovered = style::nav_tab(false)(&dark, button::Status::Hovered);
    assert_eq!(bg_color(hovered.background), style::DARK.accent);

    let selected_row = style::sidebar_row(true)(&dark, button::Status::Active);
    assert_eq!(bg_color(selected_row.background), style::DARK.selected);
    assert_eq!(selected_row.text_color, style::DARK.fg);
    assert_eq!(selected_row.border.width, 0.0);
    let active_light = style::nav_tab(true)(&light, button::Status::Active);
    assert_eq!(bg_color(active_light.background), style::LIGHT.raised);
    assert_eq!(active_light.text_color, style::LIGHT.fg);

    let bar = style::status_bar(&light);
    assert_eq!(bg_color(bar.background), style::LIGHT.sidebar);
    let chip = style::status_chip(&dark);
    assert_eq!(chip.border.color, style::DARK.border_strong);
    assert_eq!(chip.border.width, 1.0);
    let badge = style::brand_badge(&dark);
    assert_eq!(bg_color(badge.background), style::DARK.primary);
    assert_eq!(badge.text_color, Some(style::DARK.primary_fg));
    assert_eq!(
        style::text_on_primary(&light).color,
        Some(style::LIGHT.primary_fg)
    );

    let accent = style::accent_bar(true)(&dark);
    assert_eq!(bg_color(accent.background), style::DARK.primary);
    assert!(style::accent_bar(false)(&dark).background.is_none());
    let dot = style::dot(style::INFO)(&dark);
    assert_eq!(bg_color(dot.background), style::DARK.info);
}
