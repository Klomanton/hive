//! One-line status area with an optional expandable error details line (spec §12).

use iced::widget::{button, column, row, text};
use iced::{Alignment, Element};

use crate::app::Message;
use crate::i18n;
use crate::style;

/// Renders the status line and, when present, a small "Details" toggle plus expanded details.
pub fn view<'a>(
    status: &'a str,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    let mut line = row![text(status)
        .size(style::TEXT_CAPTION)
        .style(style::text_muted)]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    if details.is_some() {
        line = line.push(
            button(text(i18n::details()).size(style::TEXT_CAPTION))
                .on_press(Message::ToggleDetails)
                .padding([2.0, 4.0])
                .style(style::ghost_button),
        );
    }
    let mut area = column![line].spacing(2.0);
    if details_open {
        if let Some(details) = details {
            area = area.push(
                text(details)
                    .size(style::TEXT_CAPTION)
                    .font(style::FONT_MONO)
                    .style(style::text_muted),
            );
        }
    }
    area.into()
}
