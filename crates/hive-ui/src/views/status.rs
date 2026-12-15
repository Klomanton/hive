//! One-line status area with an optional expandable error details line (spec §12).

use iced::widget::{button, column, row, text};
use iced::{Alignment, Element};

use crate::app::Message;
use crate::i18n;

/// Renders the status line and, when present, a small "Details" toggle plus expanded details.
pub fn view<'a>(
    status: &'a str,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    let mut line = row![text(status).size(12)]
        .spacing(8)
        .align_y(Alignment::Center);
    if details.is_some() {
        line = line.push(
            button(text(i18n::DETAILS).size(11))
                .on_press(Message::ToggleDetails)
                .style(button::text),
        );
    }
    let mut area = column![line].spacing(2);
    if details_open {
        if let Some(details) = details {
            area = area.push(text(details).size(11));
        }
    }
    area.into()
}
