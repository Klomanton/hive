//! Chat composer: prompt input, send, steer and stop actions.

use iced::widget::{button, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::Message;
use crate::i18n;

/// Renders the composer with send, steer and conditional stop controls.
pub fn view<'a>(input: &'a str, can_stop: bool, stop_requested: bool) -> Element<'a, Message> {
    let field = text_input(i18n::COMPOSER_PLACEHOLDER, input)
        .on_input(Message::ComposerChanged)
        .on_submit(Message::SendPrompt)
        .width(Length::Fill);

    let send = button(text(i18n::SEND_PROMPT)).on_press(Message::SendPrompt);
    let steer = button(text(i18n::STEER_PROMPT)).on_press(Message::SteerPrompt);

    let mut stop = button(text(if stop_requested {
        i18n::STOPPING
    } else {
        i18n::STOP
    }));
    if can_stop && !stop_requested {
        stop = stop.on_press(Message::Stop);
    }

    row![field, send, steer, stop]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
}
