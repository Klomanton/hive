//! Overlay view of an extension UI prompt dialog (T12, spec §5.4, §12).

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length, Theme};

use crate::app::Message;
use crate::i18n;
use crate::prompt_dialog::{DialogState, PromptDialog, PromptDialogKind};

/// Renders the head prompt dialog with its queue position and controls.
///
/// Expired dialogs render read-only with only a dismiss control; open dialogs render controls
/// for their kind plus submit and cancel buttons.
pub fn view<'a>(dialog: &'a PromptDialog, position: usize, total: usize) -> Element<'a, Message> {
    let title = dialog
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or(i18n::PROMPT_DIALOG_TITLE);
    let header = row![
        text(title).size(16),
        Space::new().width(Length::Fill),
        text(format!("{} {position}/{total}", i18n::DIALOG_QUEUE_LABEL)).size(11),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![header].spacing(8).width(Length::Fill);
    if let Some(message) = dialog
        .message
        .as_deref()
        .filter(|message| !message.trim().is_empty())
    {
        body = body.push(text(message).size(13));
    }

    if dialog.state == DialogState::Expired {
        body = body.push(text(i18n::DIALOG_EXPIRED).size(12));
        let dismiss = button(text(i18n::DIALOG_DISMISS)).on_press(Message::DialogCancel);
        body =
            body.push(row![Space::new().width(Length::Fill), dismiss].align_y(Alignment::Center));
    } else {
        body = body.push(kind_controls(dialog));
        let submit = button(text(i18n::DIALOG_SUBMIT))
            .on_press(Message::DialogSubmit)
            .style(button::primary);
        let cancel = button(text(i18n::CANCEL))
            .on_press(Message::DialogCancel)
            .style(button::secondary);
        body = body.push(
            row![Space::new().width(Length::Fill), cancel, submit]
                .spacing(8)
                .align_y(Alignment::Center),
        );
    }

    let panel = container(body)
        .padding(12)
        .width(Length::Fixed(460.0))
        .style(container::bordered_box);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}

fn kind_controls<'a>(dialog: &'a PromptDialog) -> Element<'a, Message> {
    match &dialog.kind {
        PromptDialogKind::Confirm { confirmed } => {
            let yes = button(text(i18n::DIALOG_CONFIRM_YES))
                .on_press(Message::DialogConfirmSelected(true))
                .style(choice_style(*confirmed));
            let no = button(text(i18n::DIALOG_CONFIRM_NO))
                .on_press(Message::DialogConfirmSelected(false))
                .style(choice_style(!*confirmed));
            let state = if *confirmed {
                i18n::DIALOG_CONFIRMED_YES
            } else {
                i18n::DIALOG_CONFIRMED_NO
            };
            column![
                text(state).size(12),
                row![yes, no].spacing(8).align_y(Alignment::Center),
            ]
            .spacing(6)
            .into()
        }
        PromptDialogKind::Select { options, selected } => {
            if options.is_empty() {
                return text(i18n::DIALOG_NO_OPTIONS).size(12).into();
            }
            let mut list = column![].spacing(4).width(Length::Fill);
            for (index, option) in options.iter().enumerate() {
                let is_selected = *selected == Some(index);
                let choice = button(text(option.as_str()))
                    .width(Length::Fill)
                    .on_press(Message::DialogSelectOption(index))
                    .style(if is_selected {
                        button::primary
                    } else {
                        button::secondary
                    });
                list = list.push(choice);
            }
            scrollable(list).height(Length::Fixed(180.0)).into()
        }
        PromptDialogKind::Input { text, .. } => {
            text_input(i18n::DIALOG_INPUT_PLACEHOLDER, text.as_str())
                .on_input(Message::DialogTextChanged)
                .on_submit(Message::DialogSubmit)
                .width(Length::Fill)
                .into()
        }
        PromptDialogKind::Editor { text } => {
            text_input(i18n::DIALOG_EDITOR_PLACEHOLDER, text.as_str())
                .on_input(Message::DialogTextChanged)
                .on_submit(Message::DialogSubmit)
                .width(Length::Fill)
                .into()
        }
    }
}

fn choice_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status| {
        if selected {
            button::primary(theme, status)
        } else {
            button::secondary(theme, status)
        }
    }
}
