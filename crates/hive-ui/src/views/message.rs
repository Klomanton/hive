//! Chat timeline entries: committed messages, streaming assistant text and tool cards.

use iced::widget::{column, container, markdown, row, text};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::chat::{ChatMessage, ToolCard};
use crate::i18n;

/// Renders one committed chat message through the Iced markdown widget.
pub fn view<'a>(
    message: &'a ChatMessage,
    items: &'a [markdown::Item],
    theme: &Theme,
) -> Element<'a, Message> {
    let role = match message.role.as_str() {
        "user" => i18n::ROLE_USER,
        _ => i18n::ROLE_ASSISTANT,
    };
    message_bubble(role, &message.text, items, theme)
}

/// Renders live streaming assistant text through the Iced markdown widget.
pub fn streaming<'a>(
    text_value: &'a str,
    items: &'a [markdown::Item],
    theme: &Theme,
) -> Element<'a, Message> {
    message_bubble(i18n::ROLE_ASSISTANT, text_value, items, theme)
}

fn message_bubble<'a>(
    role: &'static str,
    text_value: &'a str,
    items: &'a [markdown::Item],
    theme: &Theme,
) -> Element<'a, Message> {
    let body: Element<'a, Message> = if items.is_empty() {
        text(text_value.to_owned()).into()
    } else {
        markdown::view(items.iter(), theme).map(Message::LinkClicked)
    };
    container(
        column![text(role).size(12), body]
            .spacing(4)
            .width(Length::Fill),
    )
    .padding(8)
    .width(Length::Fill)
    .style(container::rounded_box)
    .into()
}

/// Renders one tool execution card with its name, arguments summary and state.
pub fn tool_card<'a>(card: &'a ToolCard) -> Element<'a, Message> {
    let state = if card.running {
        i18n::TOOL_RUNNING
    } else if card.is_error {
        i18n::TOOL_ERROR
    } else {
        i18n::TOOL_DONE
    };
    let header = row![
        text(card.name.clone()).size(14),
        text(format!("[{state}]")).size(12),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    container(
        column![header, text(card.args_summary.clone()).size(12)]
            .spacing(4)
            .width(Length::Fill),
    )
    .padding(8)
    .width(Length::Fill)
    .style(container::bordered_box)
    .into()
}
