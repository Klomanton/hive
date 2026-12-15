//! Model and thinking-level selectors for an active session.

use iced::widget::{pick_list, row, text};
use iced::{Alignment, Element, Theme};

use crate::app::Message;
use crate::chat::ChatModel;
use crate::i18n;

/// Built-in model choices offered by the picker.
pub const MODELS: &[&str] = &[
    "qwen-token-plan-individual/deepseek-v4.1-flash-1017",
    "opencode-go/deepseek-v4.1-flash",
];

/// Built-in thinking-level choices offered by the picker.
pub const THINKING_LEVELS: &[&str] = &["off", "low", "medium", "high"];

/// Renders model and thinking level pickers bound to the current session state.
pub fn view<'a>(model: &'a ChatModel, _theme: &Theme) -> Element<'a, Message> {
    let models = options_with(MODELS, model.selected_model());
    let selected_model = non_empty(model.selected_model());
    let model_picker = pick_list(models, selected_model, Message::ModelSelected)
        .placeholder(i18n::MODEL_PLACEHOLDER)
        .width(260);

    let levels = options_with(THINKING_LEVELS, model.thinking_level());
    let selected_level = non_empty(model.thinking_level());
    let level_picker = pick_list(levels, selected_level, Message::ThinkingLevelSelected)
        .placeholder(i18n::THINKING_PLACEHOLDER)
        .width(110);

    row![
        text(i18n::MODEL_LABEL).size(12),
        model_picker,
        text(i18n::THINKING_LABEL).size(12),
        level_picker,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn options_with(defaults: &[&str], selected: &str) -> Vec<String> {
    let mut options: Vec<String> = defaults.iter().map(|value| (*value).to_owned()).collect();
    if !selected.is_empty() && !options.iter().any(|option| option == selected) {
        options.push(selected.to_owned());
    }
    options
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}
