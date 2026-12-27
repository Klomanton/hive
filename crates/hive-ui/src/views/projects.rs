//! Left projects panel: project search, grouped sessions, add/remove and empty states.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::{Message, SIDEBAR_WIDTH};
use crate::i18n;
use crate::icons;
use crate::projects::ProjectList;
use crate::sessions::{ProjectSessions, SessionTab};
use crate::style;
use crate::views::status_badge;

/// Maximum number of session title characters shown in the compact sidebar.
pub const SESSION_TITLE_MAX: usize = 20;

/// Truncates a sidebar session title to [`SESSION_TITLE_MAX`] characters plus an ellipsis.
pub fn truncate_session_title(title: &str) -> String {
    let count = title.chars().count();
    if count <= SESSION_TITLE_MAX {
        return title.to_owned();
    }
    let mut truncated: String = title.chars().take(SESSION_TITLE_MAX).collect();
    truncated.push('…');
    truncated
}

/// Renders the projects panel without session groups.
pub fn view<'a>(projects: &'a ProjectList, selected: Option<&'a Path>) -> Element<'a, Message> {
    view_with_sessions(projects, selected, None, None)
}

/// Renders the projects panel with sessions grouped per project (spec §12).
pub fn view_with_sessions<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    sessions: Option<&'a ProjectSessions>,
    active_session: Option<&'a str>,
) -> Element<'a, Message> {
    view_full(projects, selected, sessions, active_session, "")
}

/// One project group visible in the sidebar after applying the search filter.
#[derive(Debug, PartialEq, Eq)]
pub struct FilteredGroup<'a> {
    /// Project name as displayed, including the missing-directory suffix when applicable.
    pub display_name: String,
    pub path: PathBuf,
    pub is_selected: bool,
    pub sessions: Vec<&'a SessionTab>,
}

/// Result of filtering sidebar projects and session groups.
#[derive(Debug, PartialEq, Eq)]
pub struct FilteredSidebar<'a> {
    /// Visible groups in sidebar order.
    pub groups: Vec<FilteredGroup<'a>>,
    /// Empty-state text when no group matches, otherwise `None`.
    pub empty_message: Option<&'static str>,
}

/// Filters projects and session groups by a case-insensitive substring query.
///
/// A matching project name keeps all of its sessions; otherwise only sessions whose title
/// contains the query remain. Projects with neither a matching name nor matching sessions are
/// hidden. Session groups that are not in `projects` are filtered the same way. When nothing
/// matches, the result carries the sidebar empty-state message.
pub fn filter_sidebar<'a>(
    projects: &'a ProjectList,
    selected: Option<&Path>,
    sessions: Option<&'a ProjectSessions>,
    filter: &str,
) -> FilteredSidebar<'a> {
    let query = filter.trim().to_lowercase();
    let filter_active = !query.is_empty();
    let matches_query = |value: &str| !filter_active || value.to_lowercase().contains(&query);

    let mut groups = Vec::new();
    let mut listed_paths = BTreeSet::new();

    for entry in projects.entries() {
        listed_paths.insert(entry.path.clone());
        let display_name = if entry.valid {
            entry.name.clone()
        } else {
            format!("{} ({})", entry.name, i18n::project_missing())
        };
        let project_matches = matches_query(&entry.name) || matches_query(&display_name);
        let project_sessions: Vec<&SessionTab> = sessions
            .map(|groups| groups.sessions_for(&entry.path).iter().collect())
            .unwrap_or_default();
        let visible_sessions: Vec<&SessionTab> = if !filter_active || project_matches {
            project_sessions
        } else {
            project_sessions
                .into_iter()
                .filter(|tab| matches_query(&tab.title))
                .collect()
        };
        if filter_active && !project_matches && visible_sessions.is_empty() {
            continue;
        }
        groups.push(FilteredGroup {
            display_name,
            path: entry.path.clone(),
            is_selected: selected == Some(entry.path.as_path()),
            sessions: visible_sessions,
        });
    }

    if let Some(session_groups) = sessions {
        for (path, tabs) in session_groups.groups() {
            if listed_paths.contains(path) || tabs.is_empty() {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            let project_matches = matches_query(&name);
            let visible_tabs: Vec<&SessionTab> = if !filter_active || project_matches {
                tabs.iter().collect()
            } else {
                tabs.iter()
                    .filter(|tab| matches_query(&tab.title))
                    .collect()
            };
            if filter_active && !project_matches && visible_tabs.is_empty() {
                continue;
            }
            groups.push(FilteredGroup {
                display_name: name,
                path: path.clone(),
                is_selected: selected == Some(path.as_path()),
                sessions: visible_tabs,
            });
        }
    }

    let empty_message = if groups.is_empty() {
        let has_any = !projects.entries().is_empty()
            || sessions.is_some_and(|session_groups| session_groups.project_count() > 0);
        Some(if filter_active && has_any {
            i18n::sidebar_no_matches()
        } else {
            i18n::empty_no_projects()
        })
    } else {
        None
    };

    FilteredSidebar {
        groups,
        empty_message,
    }
}

/// Renders the full sidebar with the project/session search filter applied.
///
/// Filtering is delegated to [`filter_sidebar`].
pub fn view_full<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    sessions: Option<&'a ProjectSessions>,
    active_session: Option<&'a str>,
    filter: &'a str,
) -> Element<'a, Message> {
    let header = row![
        text(i18n::projects_title().to_uppercase())
            .size(style::TEXT_CAPTION)
            .font(semibold())
            .style(style::text_muted),
        Space::new().width(Length::Fill),
        icon_button(icons::plus(), Message::BeginAddProject),
    ]
    .spacing(style::SPACE_XS)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let search = container(
        text_input(i18n::search_projects_placeholder(), filter)
            .on_input(Message::SidebarSearchChanged)
            .padding([6.0, 8.0])
            .size(style::TEXT_BODY)
            .style(style::input)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .center_y(Length::Fixed(32.0));

    let filtered = filter_sidebar(projects, selected, sessions, filter);
    let mut entries = column![].spacing(style::SPACE_SM);

    for group in filtered.groups {
        let mut group_column = column![project_group(
            group.display_name,
            group.sessions.len(),
            group.is_selected,
            group.path,
        )]
        .spacing(style::SPACE_XS);

        if sessions.is_some() {
            if group.sessions.is_empty() {
                if group.is_selected {
                    group_column = group_column.push(empty_sessions_note());
                }
            } else {
                for tab in group.sessions {
                    group_column = group_column.push(session_row(tab, active_session));
                }
            }
        }
        entries = entries.push(group_column);
    }

    if let Some(message) = filtered.empty_message {
        entries = column![empty_card(message)].spacing(style::SPACE_SM);
    }

    let new_session = button(
        row![
            icons::plus().size(14).style(style::text_muted),
            text(i18n::new_session_label())
                .size(style::TEXT_BODY)
                .style(style::text_primary),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center),
    )
    .on_press(Message::NewSession)
    .width(Length::Fill)
    .padding([8.0, 10.0])
    .style(style::ghost_button);

    let mut panel = column![header, search].spacing(style::SPACE_SM);
    panel = panel.push(
        scrollable(entries)
            .height(Length::Fill)
            .style(style::scrollable),
    );
    panel = panel.push(new_session);

    container(panel)
        .width(Length::Fixed(SIDEBAR_WIDTH))
        .height(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::sidebar)
        .into()
}

fn project_group<'a>(
    name: String,
    session_count: usize,
    is_selected: bool,
    path: PathBuf,
) -> Element<'a, Message> {
    let label = row![
        icons::folder().size(14).style(style::text_muted),
        text(name)
            .size(style::TEXT_SECONDARY)
            .font(semibold())
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        text(session_count.to_string())
            .size(style::TEXT_MIN)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let select = button(label)
        .on_press(Message::ProjectSelected(path.clone()))
        .padding([4.0, 6.0])
        .width(Length::Fill)
        .style(style::sidebar_row(is_selected));

    let mut project_row = row![select]
        .spacing(style::SPACE_XS)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if is_selected {
        project_row = project_row.push(icon_button(icons::x(), Message::RemoveProject(path)));
    }
    project_row.into()
}

fn session_row<'a>(tab: &'a SessionTab, active_session: Option<&'a str>) -> Element<'a, Message> {
    let is_active = active_session == Some(tab.id.as_str());
    let title = truncate_session_title(&tab.title);
    let title_style = if is_active {
        style::text_primary
    } else {
        style::text_secondary
    };
    let dot = container(
        Space::new()
            .width(Length::Fixed(8.0))
            .height(Length::Fixed(8.0)),
    )
    .style(status_badge::dot(tab.badge));

    let content = column![
        text(title).size(style::TEXT_SECONDARY).style(title_style),
        text(status_badge::label(tab.badge))
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(0)
    .width(Length::Fill);

    let body = row![dot, content]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let row = row![
        container(
            Space::new()
                .width(Length::Fixed(3.0))
                .height(Length::Fixed(36.0)),
        )
        .style(style::accent_bar(is_active)),
        container(body).padding([4.0, 8.0]).width(Length::Fill),
    ]
    .spacing(0)
    .height(Length::Fixed(36.0))
    .align_y(Alignment::Center);

    button(row)
        .width(Length::Fill)
        .height(Length::Fixed(36.0))
        .padding(0)
        .on_press(Message::ActivateTab(tab.id.clone()))
        .style(style::sidebar_row(is_active))
        .into()
}

fn empty_card<'a>(message: &'a str) -> Element<'a, Message> {
    container(
        text(message)
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    )
    .padding(style::SPACE_SM)
    .width(Length::Fill)
    .style(style::card)
    .into()
}

fn empty_sessions_note<'a>() -> Element<'a, Message> {
    container(
        text(i18n::empty_no_sessions())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    )
    .padding([4.0, 10.0])
    .into()
}

fn icon_button<'a>(icon: icons::Icon, message: Message) -> Element<'a, Message> {
    button(container(icon.size(16).style(style::text_muted)).center(Length::Fill))
        .on_press(message)
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(style::ghost_button)
        .into()
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}
