//! Modal dialog announcing an available hive update and the CLI install command.

use iced::widget::{button, column, container, row, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::style;

/// CLI command shown in the dialog to install the update.
pub const INSTALL_COMMAND: &str = "hive-cli update";

/// Renders the update-available dialog for release version `latest`.
pub fn view<'a>(latest: &'a str) -> Element<'a, Message> {
    let header = text(i18n::update_dialog_title())
        .size(style::TEXT_TITLE)
        .font(Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .style(style::text_primary);

    let body = text(i18n::update_dialog_body(latest, hive_core::VERSION))
        .size(style::TEXT_SECONDARY)
        .style(style::text_secondary);

    let instruction = text(i18n::update_dialog_instruction())
        .size(style::TEXT_SECONDARY)
        .style(style::text_primary);

    let command = container(
        text(INSTALL_COMMAND)
            .size(style::TEXT_BODY)
            .font(style::FONT_MONO)
            .style(style::text_primary),
    )
    .padding([8.0, 10.0])
    .width(Length::Fill)
    .style(style::card);

    let explanation = text(i18n::update_dialog_explanation())
        .size(style::TEXT_CAPTION)
        .style(style::text_muted);

    let release_url = format!("https://github.com/Klomanton/hive/releases/tag/v{latest}");
    let footer = row![
        Space::new().width(Length::Fill),
        button(text(i18n::update_release_notes()).size(style::TEXT_BODY))
            .on_press(Message::LinkClicked(release_url))
            .padding([6.0, 12.0])
            .style(style::secondary_button),
        button(text(i18n::update_close()).size(style::TEXT_BODY))
            .on_press(Message::CloseUpdateDialog)
            .padding([6.0, 12.0])
            .style(style::primary_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let panel = container(
        column![header, body, instruction, command, explanation, footer]
            .spacing(style::SPACE_MD)
            .width(Length::Fill),
    )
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
