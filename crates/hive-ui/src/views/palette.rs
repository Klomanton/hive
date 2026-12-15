//! Project palette overlay for Ctrl+P: filter input and keyboard/click selection (spec §12).

use std::path::Path;

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::i18n;
use crate::projects::{ProjectEntry, ProjectList};

/// Projects matching the palette filter, in display order.
pub fn matching<'a>(projects: &'a ProjectList, filter: &str) -> Vec<&'a ProjectEntry> {
    let query = filter.trim().to_lowercase();
    projects
        .entries()
        .iter()
        .filter(|entry| {
            query.is_empty()
                || entry.name.to_lowercase().contains(&query)
                || entry.path.to_string_lossy().to_lowercase().contains(&query)
        })
        .collect()
}

/// Renders the project palette overlay with filter input and selectable project list.
pub fn view<'a>(
    projects: &'a ProjectList,
    selected: Option<&'a Path>,
    filter: &'a str,
) -> Element<'a, Message> {
    let header = row![
        text(i18n::PROJECT_PALETTE).size(14),
        Space::new().width(Length::Fill),
        button(text(i18n::CANCEL))
            .on_press(Message::CloseProjectPalette)
            .style(button::text),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let input = text_input(i18n::PROJECT_PALETTE, filter)
        .on_input(Message::PaletteFilterChanged)
        .on_submit(Message::PaletteSubmit)
        .width(Length::Fill);

    let entries = matching(projects, filter);
    let mut list = column![].spacing(4).width(Length::Fill);
    if entries.is_empty() {
        list = list.push(
            container(text(i18n::EMPTY_NO_PROJECTS))
                .padding(8)
                .style(container::rounded_box),
        );
    } else {
        for entry in entries {
            let is_selected = selected == Some(entry.path.as_path());
            let label = if entry.valid {
                entry.name.clone()
            } else {
                format!("{} ({})", entry.name, i18n::PROJECT_MISSING)
            };
            let select = button(text(label))
                .width(Length::Fill)
                .on_press(Message::PaletteProjectSelected(entry.path.clone()))
                .style(move |theme: &Theme, status| {
                    if is_selected {
                        button::primary(theme, status)
                    } else {
                        button::secondary(theme, status)
                    }
                });
            list = list.push(select);
        }
    }

    let panel = container(
        column![header, input, scrollable(list).height(Length::Fixed(240.0))]
            .spacing(8)
            .width(Length::Fill),
    )
    .padding(12)
    .max_width(460.0)
    .style(container::bordered_box);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .into()
}
