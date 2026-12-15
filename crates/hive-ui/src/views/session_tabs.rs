//! Session tab strip with status badges, close buttons and status counters.

use std::collections::BTreeMap;

use iced::widget::{button, container, row, text};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::i18n;
use crate::sessions::{SessionTabs, StatusCounts};
use crate::views::status_badge;

/// Renders the tab strip above the pane grid.
pub fn view<'a>(tabs: &'a SessionTabs) -> Element<'a, Message> {
    view_with_statuses(tabs, None)
}

/// Renders the tab strip with optional per-session extension status markers.
pub fn view_with_statuses<'a>(
    tabs: &'a SessionTabs,
    statuses: Option<&'a BTreeMap<String, String>>,
) -> Element<'a, Message> {
    let active = tabs.active();
    let mut strip = row![].spacing(4).align_y(Alignment::Center);

    if tabs.tabs().is_empty() {
        strip = strip.push(text(i18n::SESSION_PLACEHOLDER).size(12));
    } else {
        for tab in tabs.tabs() {
            let is_active = active == Some(tab.id.as_str());
            let select = button(text(tab.title.as_str()).size(12))
                .on_press(Message::ActivateTab(tab.id.clone()))
                .style(move |theme: &Theme, status| {
                    if is_active {
                        button::primary(theme, status)
                    } else {
                        button::secondary(theme, status)
                    }
                });
            let close = button(text(i18n::CLOSE_TAB_BUTTON))
                .on_press(Message::RequestCloseTab(tab.id.clone()))
                .style(button::text);
            let mut item = row![select].spacing(2).align_y(Alignment::Center);
            if let Some(marker) = statuses.and_then(|statuses| statuses.get(&tab.id)) {
                item = item.push(text(marker.as_str()).size(10));
            }
            item = item.push(status_badge::view(tab.badge)).push(close);
            strip = strip.push(item);
        }
    }

    container(strip)
        .width(Length::Fill)
        .padding(4)
        .style(container::bordered_box)
        .into()
}

/// Renders the aggregated status counters matching the `status.json` counts block.
pub fn counts_view<'a>(counts: StatusCounts) -> Element<'a, Message> {
    let counter = |label: &'static str, value: usize| text(format!("{label}: {value}")).size(11);
    row![
        counter(i18n::COUNTS_RUNNING, counts.running),
        counter(i18n::COUNTS_WAITING, counts.waiting),
        counter(i18n::COUNTS_ERROR, counts.error),
        counter(i18n::COUNTS_QUEUED, counts.queued),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}
