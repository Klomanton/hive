//! Reusable empty-state card centered on the page (wave U3a).
//!
//! An empty state has a 20 px semibold title, one line of secondary body text, up to two
//! call-to-action buttons (primary first) and an optional list of keyboard shortcut hints.
//! Pages pass localized strings and ready-to-send [`Message`]s, so the card owns no state
//! and every action is wired by the caller.

use iced::widget::{button, column, container, row, text};
use iced::{alignment, font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::style;

/// Renders the centered empty-state card.
///
/// `primary` is the main call to action (`primary_button`); `secondary` is an optional
/// quieter action (`secondary_button`). Each `hints` entry is a `(key, description)` pair
/// rendered as a bordered mono keycap chip followed by a muted caption.
pub fn view<'a>(
    title: &'a str,
    body: &'a str,
    primary: Option<(&'a str, Message)>,
    secondary: Option<(&'a str, Message)>,
    hints: &[(&'a str, &'a str)],
) -> Element<'a, Message> {
    let heading = text(title)
        .size(style::TEXT_PAGE_TITLE)
        .font(semibold())
        .style(style::text_primary)
        .width(Length::Fill)
        .align_x(alignment::Horizontal::Center);

    let description = text(body)
        .size(style::TEXT_BODY)
        .style(style::text_secondary)
        .width(Length::Fill)
        .align_x(alignment::Horizontal::Center);

    let mut content = column![heading, description]
        .spacing(style::SPACE_MD)
        .width(Length::Fill);

    if primary.is_some() || secondary.is_some() {
        let mut buttons = row![].spacing(style::SPACE_SM).align_y(Alignment::Center);
        if let Some((label, message)) = primary {
            buttons = buttons.push(
                button(text(label).size(style::TEXT_BODY))
                    .on_press(message)
                    .padding([style::SPACE_SM, style::SPACE_LG])
                    .style(style::primary_button),
            );
        }
        if let Some((label, message)) = secondary {
            buttons = buttons.push(
                button(text(label).size(style::TEXT_BODY))
                    .on_press(message)
                    .padding([style::SPACE_SM, style::SPACE_LG])
                    .style(style::secondary_button),
            );
        }
        content = content.push(
            container(buttons)
                .width(Length::Fill)
                .center_x(Length::Fill),
        );
    }

    if !hints.is_empty() {
        let mut hint_rows = column![].spacing(style::SPACE_SM).width(Length::Fill);
        for &(key, description) in hints {
            hint_rows = hint_rows.push(hint_row(key, description));
        }
        content = content.push(hint_rows);
    }

    let card = container(content)
        .padding(style::SPACE_XL)
        .max_width(520.0)
        .style(style::empty_card);

    container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(style::SPACE_XL)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}

fn hint_row<'a>(key: &'a str, description: &'a str) -> Element<'a, Message> {
    row![
        container(
            text(key)
                .size(style::TEXT_MIN)
                .font(style::FONT_MONO)
                .style(style::text_secondary),
        )
        .padding([1.0, 5.0])
        .style(style::status_chip),
        text(description)
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .into()
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}
