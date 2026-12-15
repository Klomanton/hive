//! Left projects panel: scanned project folders, selection, add/remove and empty state.

use std::path::Path;

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::i18n;
use crate::projects::ProjectList;

/// Renders the projects panel.
pub fn view<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    project_input: Option<&'a str>,
) -> Element<'a, Message> {
    let header = row![
        text(i18n::PROJECTS_TITLE).size(18),
        Space::new().width(Length::Fill),
        button(text(i18n::ADD_PROJECT)).on_press(Message::BeginAddProject),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut entries = column![].spacing(4);
    if projects.entries().is_empty() {
        entries = entries.push(
            container(text(i18n::EMPTY_NO_PROJECTS))
                .padding(8)
                .style(container::rounded_box),
        );
    } else {
        for entry in projects.entries() {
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
            entries = entries.push(row![select, remove].spacing(4));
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
