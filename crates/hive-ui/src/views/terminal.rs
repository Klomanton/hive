//! Shell terminal page (T21; spec §3 UC-9, §12).
//!
//! Renders the terminal tab strip, the active pane's screen text, the
//! single-line empty state and the command input.

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::terminal::TerminalTabs;
use crate::views::status;

/// Renders the terminal page.
pub fn view<'a>(tabs: &'a TerminalTabs, input: &'a str) -> Element<'a, Message> {
    view_with_status(tabs, input, None, None, false)
}

/// Renders the terminal page with an optional status line and error details.
pub fn view_with_status<'a>(
    tabs: &'a TerminalTabs,
    input: &'a str,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    let mut layout = column![text(i18n::TERMINAL_TITLE).size(18)].spacing(8);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }

    if tabs.tabs().is_empty() {
        let empty = column![
            container(text(tabs.empty_text()).size(12))
                .padding(8)
                .width(Length::Fill)
                .style(container::rounded_box),
            button(text(i18n::TERMINAL_OPEN))
                .on_press(Message::TerminalOpenTab)
                .style(button::primary),
        ]
        .spacing(8)
        .width(Length::Fill);
        layout = layout.push(empty);
    } else {
        let mut strip = row![].spacing(6).align_y(Alignment::Center);
        let active = tabs.active();
        for tab in tabs.tabs() {
            let is_active = active == Some(tab.id);
            let select = button(text(tab.title.as_str()).size(13))
                .on_press(Message::TerminalActivateTab(tab.id))
                .style(move |theme, status| {
                    if is_active {
                        button::primary(theme, status)
                    } else {
                        button::secondary(theme, status)
                    }
                });
            let close = button(text(i18n::TERMINAL_CLOSE).size(11))
                .on_press(Message::TerminalCloseTab(tab.id))
                .style(button::text);
            strip = strip.push(select).push(close);
        }
        layout = layout.push(strip);

        if let Some(tab) = tabs.active_tab() {
            let screen: Element<'_, Message> = match &tab.pane {
                Some(pane) => scrollable(text(pane.screen_text()).size(12).font(Font::MONOSPACE))
                    .height(Length::Fill)
                    .into(),
                None => container(text(i18n::TERMINAL_PANE_UNAVAILABLE).size(12))
                    .padding(8)
                    .width(Length::Fill)
                    .style(container::rounded_box)
                    .into(),
            };
            layout = layout.push(container(screen).height(Length::Fill).width(Length::Fill));

            let submit = button(text(i18n::TERMINAL_SEND))
                .on_press(Message::TerminalSubmit)
                .style(button::primary);
            let command = text_input(i18n::TERMINAL_INPUT_PLACEHOLDER, input)
                .on_input(Message::TerminalInputChanged)
                .on_submit(Message::TerminalSubmit)
                .width(Length::Fill);
            layout = layout.push(row![command, submit].spacing(6).align_y(Alignment::Center));
        }
    }

    container(layout)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
        .into()
}
