//! Folder picker overlay for adding a project: browse folders, type a path and confirm the
//! current directory (spec §12).

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{alignment, font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::folder_picker::FolderPicker;
use crate::i18n;
use crate::style;

/// Renders the folder picker overlay with path field, subfolder list and confirm/cancel actions.
pub fn view<'a>(picker: &'a FolderPicker) -> Element<'a, Message> {
    let header = row![
        text(i18n::add_project())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CancelAddProject)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let path_row = row![
        button(text(i18n::folder_up()).size(style::TEXT_BODY))
            .on_press(Message::FolderPickerUp)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
        text_input(i18n::folder_path_placeholder(), picker.path_input())
            .on_input(Message::FolderPickerPathChanged)
            .on_submit(Message::FolderPickerPathSubmitted)
            .padding([6.0, 10.0])
            .size(style::TEXT_BODY)
            .style(style::input)
            .width(Length::Fill),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let mut body = column![header, path_row]
        .spacing(style::SPACE_SM)
        .width(Length::Fill);

    if let Some(error) = picker.error() {
        body = body.push(
            text(error)
                .size(style::TEXT_SECONDARY)
                .style(style::text_danger),
        );
    }

    let mut list = column![].spacing(style::SPACE_XS).width(Length::Fill);
    if picker.entries().is_empty() {
        list = list.push(
            container(
                text(i18n::folder_empty())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .padding(style::SPACE_MD)
            .width(Length::Fill)
            .style(style::card),
        );
    } else {
        for entry in picker.entries() {
            let label = if entry.is_git_repo {
                format!("{} ({})", entry.name, i18n::folder_git_badge())
            } else {
                entry.name.clone()
            };
            let open = button(
                container(
                    text(label)
                        .size(style::TEXT_SECONDARY)
                        .style(style::text_secondary),
                )
                .width(Length::Fill)
                .align_x(alignment::Horizontal::Left),
            )
            .width(Length::Fill)
            .padding([6.0, 10.0])
            .on_press(Message::FolderPickerNavigate(entry.path.clone()))
            .style(style::sidebar_item(false));
            list = list.push(open);
        }
    }

    body = body.push(
        scrollable(list)
            .style(style::scrollable)
            .height(Length::Fixed(280.0)),
    );

    let footer = row![
        button(text(i18n::folder_add_current()).size(style::TEXT_BODY))
            .on_press(Message::FolderPickerConfirm)
            .padding([6.0, 12.0])
            .style(style::primary_button),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CancelAddProject)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    body = body.push(footer);

    let panel = container(body)
        .padding(style::SPACE_LG)
        .max_width(520.0)
        .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}
