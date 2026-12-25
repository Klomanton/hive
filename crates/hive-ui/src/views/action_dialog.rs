//! Overlay view of an action confirmation dialog (T74, spec §9.2, §12).

use hive_mod_api::FieldKind;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::action_dialog::{ActionDialog, ActionDialogState, FormField};
use crate::app::Message;
use crate::i18n;

/// Renders the action confirmation dialog for the current dialog state.
pub fn view<'a>(dialog: &'a ActionDialog) -> Element<'a, Message> {
    let title = if dialog.spec.label.trim().is_empty() {
        i18n::ACTION_DIALOG_TITLE
    } else {
        dialog.spec.label.as_str()
    };
    let header = row![
        text(title).size(16),
        Space::new().width(Length::Fill),
        text(dialog.spec.id.clone()).size(11),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![header].spacing(8).width(Length::Fill);

    match &dialog.state {
        ActionDialogState::Editing => {
            body = body.push(fields_section(dialog, true));
            body = body.push(
                row![
                    Space::new().width(Length::Fill),
                    secondary_button(i18n::ACTION_DIALOG_CANCEL)
                        .on_press(Message::ActionDialogCancel),
                    button(text(i18n::ACTION_DIALOG_PREVIEW))
                        .on_press(Message::ActionDialogPreview)
                        .style(button::primary),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Previewing => {
            body = body.push(fields_section(dialog, false));
            body = body.push(payload_preview_section(dialog));
            body = body.push(
                row![
                    Space::new().width(Length::Fill),
                    secondary_button(i18n::ACTION_DIALOG_CANCEL)
                        .on_press(Message::ActionDialogCancel),
                    button(text(i18n::ACTION_DIALOG_CONFIRM))
                        .on_press(Message::ActionDialogConfirm)
                        .style(button::primary),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Submitting => {
            body = body.push(fields_section(dialog, false));
            body = body.push(payload_preview_section(dialog));
            body = body.push(
                row![
                    text(i18n::ACTION_DIALOG_SUBMITTING).size(12),
                    Space::new().width(Length::Fill),
                    secondary_button(i18n::ACTION_DIALOG_CANCEL)
                        .on_press(Message::ActionDialogCancel),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Done(message) => {
            body = body.push(text(i18n::ACTION_DIALOG_DONE).size(13));
            body = body.push(text(message.clone()).size(12));
            body = body.push(close_row());
        }
        ActionDialogState::Failed(reason) => {
            body = body.push(text(i18n::ACTION_DIALOG_FAILED).size(13));
            body = body.push(text(reason.clone()).size(12));
            body = body.push(close_row());
        }
        ActionDialogState::Cancelled => {
            body = body.push(text(i18n::ACTION_DIALOG_CANCELLED).size(13));
            body = body.push(close_row());
        }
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

fn secondary_button(label: &'static str) -> iced::widget::Button<'static, Message> {
    button(text(label)).style(button::secondary)
}

fn close_row<'a>() -> Element<'a, Message> {
    row![
        Space::new().width(Length::Fill),
        secondary_button(i18n::ACTION_DIALOG_CLOSE).on_press(Message::ActionDialogClose),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn fields_section<'a>(dialog: &'a ActionDialog, editable: bool) -> Element<'a, Message> {
    let mut section = column![text(i18n::ACTION_DIALOG_FIELDS).size(13)].spacing(6);
    if dialog.fields().is_empty() {
        return section
            .push(text(i18n::ACTION_DIALOG_NO_FIELDS).size(12))
            .into();
    }
    let mut fields = column![].spacing(6).width(Length::Fill);
    for field in dialog.fields() {
        fields = fields.push(field_control(field, editable));
    }
    section = section.push(scrollable(fields).height(Length::Fixed(220.0)));
    section.into()
}

fn field_control<'a>(field: &'a FormField, editable: bool) -> Element<'a, Message> {
    let label = if field.spec.label.trim().is_empty() {
        field.spec.id.as_str()
    } else {
        field.spec.label.as_str()
    };
    let mut heading = row![text(label).size(12)]
        .spacing(6)
        .align_y(Alignment::Center);
    if field.spec.required {
        heading = heading.push(text(i18n::ACTION_DIALOG_REQUIRED).size(10));
    }

    let control: Element<'a, Message> = match &field.spec.kind {
        FieldKind::Text => {
            if editable {
                let field_id = field.spec.id.clone();
                text_input(i18n::ACTION_DIALOG_TEXT_PLACEHOLDER, field.text.as_str())
                    .on_input(move |value| Message::ActionDialogTextChanged {
                        field: field_id.clone(),
                        value,
                    })
                    .on_submit(Message::ActionDialogPreview)
                    .width(Length::Fill)
                    .into()
            } else if field.text.trim().is_empty() {
                text(i18n::ACTION_DIALOG_NO_VALUE).size(12).into()
            } else {
                text(field.text.clone()).size(12).into()
            }
        }
        FieldKind::Duration => {
            if editable {
                let field_id = field.spec.id.clone();
                text_input(
                    i18n::ACTION_DIALOG_DURATION_PLACEHOLDER,
                    field.text.as_str(),
                )
                .on_input(move |value| Message::ActionDialogTextChanged {
                    field: field_id.clone(),
                    value,
                })
                .on_submit(Message::ActionDialogPreview)
                .width(Length::Fill)
                .into()
            } else if field.text.trim().is_empty() {
                text(i18n::ACTION_DIALOG_NO_VALUE).size(12).into()
            } else {
                text(field.text.clone()).size(12).into()
            }
        }
        FieldKind::Select { .. } => {
            let options = field.options();
            if editable {
                let mut buttons = row![].spacing(4).align_y(Alignment::Center);
                for (index, option) in options.iter().enumerate() {
                    let selected = field.selected == Some(index);
                    let field_id = field.spec.id.clone();
                    let style = if selected {
                        button::primary
                    } else {
                        button::secondary
                    };
                    buttons = buttons.push(
                        button(text(option.clone()).size(11))
                            .on_press(Message::ActionDialogSelect {
                                field: field_id,
                                index,
                            })
                            .style(style),
                    );
                }
                buttons.into()
            } else {
                match field.selected.and_then(|index| options.get(index)) {
                    Some(option) => text(option.clone()).size(12).into(),
                    None => text(i18n::ACTION_DIALOG_NO_SELECTION).size(12).into(),
                }
            }
        }
    };

    column![heading, control]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

fn payload_preview_section<'a>(dialog: &'a ActionDialog) -> Element<'a, Message> {
    let mut section = column![text(i18n::ACTION_DIALOG_PAYLOAD_PREVIEW).size(13)].spacing(4);
    match dialog.payload_preview() {
        Ok(payload) => {
            let rendered =
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
            section = section.push(
                container(text(rendered).size(11))
                    .padding(6)
                    .width(Length::Fill)
                    .style(container::rounded_box),
            );
        }
        Err(reason) => {
            section = section
                .push(text(format!("{}: {reason}", i18n::ACTION_DIALOG_INVALID_PAYLOAD)).size(12));
        }
    }
    section.into()
}
