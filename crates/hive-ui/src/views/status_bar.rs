//! Bottom status bar: keyboard shortcut hints on the left and the daemon/local-mode
//! indicator on the right (wave U2a).

use iced::widget::{container, row, text, Space};
use iced::{Alignment, Element, Length};

use crate::app::{Message, STATUS_BAR_HEIGHT};
use crate::i18n;
use crate::style;

/// Localized daemon indicator label for the current connection state.
pub fn daemon_label(connected: bool) -> &'static str {
    if connected {
        i18n::daemon_running()
    } else {
        i18n::daemon_local()
    }
}

/// Renders the full-width status bar for the current daemon connection state.
pub fn view<'a>(connected: bool) -> Element<'a, Message> {
    let hints = row![
        hint("Ctrl+K", i18n::commands_hint()),
        hint("Ctrl+N", i18n::new_session_label()),
        hint("Ctrl+P", i18n::projects_title()),
    ]
    .spacing(style::SPACE_MD)
    .align_y(Alignment::Center);

    let daemon = row![
        container(
            Space::new()
                .width(Length::Fixed(8.0))
                .height(Length::Fixed(8.0)),
        )
        .style(style::status_dot(connected)),
        text(daemon_label(connected))
            .size(style::TEXT_MIN)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let bar = container(
        row![hints, Space::new().width(Length::Fill), daemon]
            .width(Length::Fill)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([0.0, style::SPACE_MD])
    .center_y(Length::Fixed(STATUS_BAR_HEIGHT - 1.0))
    .style(style::status_bar);

    let divider = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::divider);

    iced::widget::column![divider, bar]
        .width(Length::Fill)
        .height(Length::Fixed(STATUS_BAR_HEIGHT))
        .spacing(0)
        .into()
}

fn hint<'a>(key: &'a str, label: &'a str) -> Element<'a, Message> {
    row![
        container(
            text(key)
                .size(style::TEXT_MIN)
                .font(style::FONT_MONO)
                .style(style::text_secondary),
        )
        .padding([1.0, 5.0])
        .style(style::status_chip),
        text(label).size(style::TEXT_MIN).style(style::text_muted),
    ]
    .spacing(style::SPACE_XS)
    .align_y(Alignment::Center)
    .into()
}
