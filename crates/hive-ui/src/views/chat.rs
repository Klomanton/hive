//! Chat session pane: timeline, streaming text, tool cards and composer.

use iced::widget::{column, container, scrollable, text};
use iced::{Element, Length, Theme};

use crate::app::Message;
use crate::chat::{ChatModel, TimelineEntry, TimelineIndicator};
use crate::i18n;
use crate::views::{input, message, model_picker};

/// Renders the complete chat pane for one session.
pub fn view<'a>(model: &'a ChatModel, input_text: &'a str, theme: &Theme) -> Element<'a, Message> {
    let timeline = container(scrollable(timeline(model, theme)).height(Length::Fill))
        .height(Length::Fill)
        .width(Length::Fill)
        .padding(8)
        .style(container::bordered_box);

    column![
        model_picker::view(model, theme),
        timeline,
        input::view(input_text, model.can_stop(), model.stop_requested()),
    ]
    .spacing(8)
    .height(Length::Fill)
    .width(Length::Fill)
    .into()
}

/// Renders only the scrollable timeline entries of a session in chronological order.
pub fn timeline<'a>(model: &'a ChatModel, theme: &Theme) -> Element<'a, Message> {
    let mut entries = column![].spacing(8).width(Length::Fill);

    let messages = model.messages();
    let parsed = model.message_markdown();
    let cards = model.tool_cards();
    for entry in model.timeline() {
        match *entry {
            TimelineEntry::Message(index) => {
                if let Some(chat_message) = messages.get(index) {
                    let items = parsed.get(index).map(Vec::as_slice).unwrap_or(&[]);
                    entries = entries.push(message::view(chat_message, items, theme));
                }
            }
            TimelineEntry::ToolCard(index) => {
                if let Some(card) = cards.get(index) {
                    entries = entries.push(message::tool_card(card));
                }
            }
            TimelineEntry::Indicator(TimelineIndicator::Compacting) => {
                entries = entries.push(text(i18n::COMPACTING).size(12));
            }
        }
    }

    if !model.streaming_text().is_empty() {
        entries = entries.push(message::streaming(
            model.streaming_text(),
            model.streaming_markdown(),
            theme,
        ));
    }

    let (steering, follow_up) = model.queue_counts();
    if steering > 0 || follow_up > 0 {
        entries = entries.push(
            text(format!(
                "{}: {steering} · {}: {follow_up}",
                i18n::QUEUE_STEER,
                i18n::QUEUE_FOLLOW_UP
            ))
            .size(12),
        );
    }

    if model.timeline().is_empty() && model.streaming_text().is_empty() {
        entries = entries.push(text(i18n::CHAT_EMPTY).size(14));
    }

    entries.into()
}
