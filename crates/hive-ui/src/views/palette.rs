//! Project palette overlay for Ctrl+P: filter input and keyboard/click selection (spec §12).

use std::path::Path;

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{alignment, font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::projects::{ProjectEntry, ProjectList};
use crate::style;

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
        text(i18n::project_palette())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CloseProjectPalette)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let input = text_input(i18n::project_palette(), filter)
        .on_input(Message::PaletteFilterChanged)
        .on_submit(Message::PaletteSubmit)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::Fill);

    let entries = matching(projects, filter);
    let mut list = column![].spacing(style::SPACE_XS).width(Length::Fill);
    if entries.is_empty() {
        list = list.push(
            container(
                text(i18n::empty_no_projects())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .padding(style::SPACE_MD)
            .width(Length::Fill)
            .style(style::card),
        );
    } else {
        for entry in entries {
            let is_selected = selected == Some(entry.path.as_path());
            let label = if entry.valid {
                entry.name.clone()
            } else {
                format!("{} ({})", entry.name, i18n::project_missing())
            };
            let select = button(
                container(
                    text(label)
                        .size(style::TEXT_SECONDARY)
                        .style(if is_selected {
                            style::text_primary
                        } else {
                            style::text_secondary
                        }),
                )
                .width(Length::Fill)
                .align_x(alignment::Horizontal::Left),
            )
            .width(Length::Fill)
            .padding([6.0, 10.0])
            .on_press(Message::PaletteProjectSelected(entry.path.clone()))
            .style(style::sidebar_item(is_selected));
            list = list.push(select);
        }
    }

    let panel = container(
        column![
            header,
            input,
            scrollable(list)
                .style(style::scrollable)
                .height(Length::Fixed(240.0))
        ]
        .spacing(style::SPACE_SM)
        .width(Length::Fill),
    )
    .padding(style::SPACE_MD)
    .max_width(460.0)
    .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}
