//! Shell terminal page (T21; spec §3 UC-9, §12).
//!
//! Renders the terminal tab strip, the active pane's screen text, the centered empty-state
//! card and the command input.

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::style;
use crate::terminal::TerminalTabs;
use crate::views::{empty, status};

/// Primary action of the terminal empty state: open a terminal tab.
pub fn empty_primary() -> (&'static str, Message) {
    (i18n::terminal_open(), Message::TerminalOpenTab)
}

/// Secondary action of the terminal empty state: return to the workspace.
pub fn empty_secondary() -> (&'static str, Message) {
    (i18n::terminal_back(), Message::CloseTerminal)
}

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
    let mut layout = column![heading(i18n::terminal_title())]
        .spacing(style::SPACE_SM)
        .height(Length::Fill);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }

    if tabs.tabs().is_empty() {
        let (primary_label, primary_message) = empty_primary();
        let (secondary_label, secondary_message) = empty_secondary();
        layout = layout.push(empty::view(
            i18n::empty_terminal_title(),
            tabs.empty_text(),
            Some((primary_label, primary_message)),
            Some((secondary_label, secondary_message)),
            &[],
        ));
    } else {
        let mut strip = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
        let active = tabs.active();
        for tab in tabs.tabs() {
            let is_active = active == Some(tab.id);
            let select = button(text(tab.title.as_str()).size(style::TEXT_SECONDARY))
                .on_press(Message::TerminalActivateTab(tab.id))
                .padding([4.0, 8.0])
                .style(style::tab_button(is_active));
            let close = button(text(i18n::terminal_close()).size(style::TEXT_CAPTION))
                .on_press(Message::TerminalCloseTab(tab.id))
                .padding([4.0, 6.0])
                .style(style::ghost_button);
            strip = strip.push(row![select, close].spacing(2.0).align_y(Alignment::Center));
        }
        layout = layout.push(strip);

        if let Some(tab) = tabs.active_tab() {
            let screen: Element<'_, Message> = match &tab.pane {
                Some(pane) => scrollable(
                    text(pane.screen_text())
                        .size(style::TEXT_SECONDARY)
                        .font(style::FONT_MONO)
                        .style(style::text_primary),
                )
                .style(style::scrollable)
                .height(Length::Fill)
                .into(),
                None => text(i18n::terminal_pane_unavailable())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted)
                    .into(),
            };
            layout = layout.push(
                container(screen)
                    .padding(style::SPACE_SM)
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .style(style::card),
            );

            let submit = button(text(i18n::terminal_send()).size(style::TEXT_BODY))
                .on_press(Message::TerminalSubmit)
                .padding([6.0, 12.0])
                .style(style::primary_button);
            let command = text_input(i18n::terminal_input_placeholder(), input)
                .on_input(Message::TerminalInputChanged)
                .on_submit(Message::TerminalSubmit)
                .padding([6.0, 10.0])
                .size(style::TEXT_BODY)
                .style(style::input)
                .width(Length::Fill);
            layout = layout.push(
                row![command, submit]
                    .spacing(style::SPACE_SM)
                    .align_y(Alignment::Center),
            );
        }
    }

    container(layout)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::panel)
        .into()
}

/// 16px semibold page section heading in the primary foreground color.
fn heading<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(style::TEXT_TITLE)
        .font(Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .style(style::text_primary)
        .into()
}
