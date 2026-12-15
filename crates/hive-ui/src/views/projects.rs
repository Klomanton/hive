//! Left projects panel: scanned project folders, per-project sessions, add/remove and empty states.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::i18n;
use crate::projects::ProjectList;
use crate::sessions::{ProjectSessions, SessionTab};
use crate::views::status_badge;

/// Renders the projects panel without session groups.
pub fn view<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    project_input: Option<&'a str>,
) -> Element<'a, Message> {
    view_with_sessions(projects, selected, project_input, None, None)
}

/// Renders the projects panel with sessions grouped per project (spec §12).
pub fn view_with_sessions<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    project_input: Option<&'a str>,
    sessions: Option<&'a ProjectSessions>,
    active_session: Option<&'a str>,
) -> Element<'a, Message> {
    view_with_sessions_and_statuses(
        projects,
        selected,
        project_input,
        sessions,
        active_session,
        None,
    )
}

/// Renders the projects panel with sessions and optional per-session extension status markers.
pub fn view_with_sessions_and_statuses<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    project_input: Option<&'a str>,
    sessions: Option<&'a ProjectSessions>,
    active_session: Option<&'a str>,
    statuses: Option<&'a BTreeMap<String, String>>,
) -> Element<'a, Message> {
    let header = row![
        text(i18n::PROJECTS_TITLE).size(18),
        Space::new().width(Length::Fill),
        button(text(i18n::ADD_PROJECT)).on_press(Message::BeginAddProject),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut entries = column![].spacing(4);
    let mut listed_paths = BTreeSet::new();
    if projects.entries().is_empty() && sessions.is_none_or(|groups| groups.project_count() == 0) {
        entries = entries.push(
            container(text(i18n::EMPTY_NO_PROJECTS))
                .padding(8)
                .style(container::rounded_box),
        );
    } else {
        for entry in projects.entries() {
            listed_paths.insert(entry.path.clone());
            let is_selected = selected == Some(entry.path.as_path());
            let label = if entry.valid {
                entry.name.clone()
            } else {
                format!("{} ({})", entry.name, i18n::PROJECT_MISSING)
            };
            let select = button(text(label))
                .width(Length::Fill)
                .on_press(Message::ProjectSelected(entry.path.clone()))
                .style(move |theme: &Theme, status| {
                    if is_selected {
                        button::primary(theme, status)
                    } else {
                        button::secondary(theme, status)
                    }
                });
            let remove = button(text(i18n::REMOVE_PROJECT))
                .on_press(Message::RemoveProject(entry.path.clone()))
                .style(button::text);
            let mut group = column![row![select, remove].spacing(4)].spacing(2);

            if let Some(sessions) = sessions {
                let project_sessions = sessions.sessions_for(&entry.path);
                if project_sessions.is_empty() {
                    if is_selected {
                        group = group.push(
                            container(text(i18n::EMPTY_NO_SESSIONS).size(11)).padding([2, 12]),
                        );
                    }
                } else {
                    for tab in project_sessions {
                        group = group.push(session_row(
                            tab,
                            active_session,
                            statuses.and_then(|statuses| statuses.get(&tab.id)),
                        ));
                    }
                }
            }
            entries = entries.push(group);
        }

        if let Some(sessions) = sessions {
            for (path, tabs) in sessions.groups() {
                if listed_paths.contains(path) || tabs.is_empty() {
                    continue;
                }
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());
                let is_selected = selected == Some(path.as_path());
                let select = button(text(name))
                    .width(Length::Fill)
                    .on_press(Message::ProjectSelected(path.clone()))
                    .style(move |theme: &Theme, status| {
                        if is_selected {
                            button::primary(theme, status)
                        } else {
                            button::secondary(theme, status)
                        }
                    });
                let mut group = column![select].spacing(2);
                for tab in tabs {
                    group = group.push(session_row(
                        tab,
                        active_session,
                        statuses.and_then(|statuses| statuses.get(&tab.id)),
                    ));
                }
                entries = entries.push(group);
            }
        }
    }

    let mut panel = column![header].spacing(12);

    if let Some(input) = project_input {
        let form = column![
            text_input(i18n::PROJECT_PATH_PLACEHOLDER, input)
                .on_input(Message::ProjectInputChanged)
                .on_submit(Message::SubmitProject),
            row![
                button(text(i18n::SAVE)).on_press(Message::SubmitProject),
                button(text(i18n::CANCEL)).on_press(Message::CancelAddProject),
            ]
            .spacing(4),
        ]
        .spacing(6);
        panel = panel.push(form);
    }

    panel = panel.push(scrollable(entries).height(Length::Fill));
    panel = panel.push(
        button(text(i18n::TOGGLE_THEME))
            .on_press(Message::ToggleTheme)
            .style(button::secondary),
    );

    container(panel)
        .width(Length::Fixed(280.0))
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
        .into()
}

fn session_row<'a>(
    tab: &'a SessionTab,
    active_session: Option<&'a str>,
    status_marker: Option<&'a String>,
) -> Element<'a, Message> {
    let is_active = active_session == Some(tab.id.as_str());
    let mut label = row![text(tab.title.as_str()).size(12)]
        .spacing(4)
        .align_y(Alignment::Center);
    if let Some(marker) = status_marker {
        label = label.push(text(marker.as_str()).size(10));
    }
    let label = label.push(status_badge::view(tab.badge));
    let button = button(label)
        .width(Length::Fill)
        .on_press(Message::ActivateTab(tab.id.clone()))
        .style(move |theme: &Theme, status| {
            if is_active {
                button::primary(theme, status)
            } else {
                button::text(theme, status)
            }
        });
    container(button).padding([0, 12]).into()
}
