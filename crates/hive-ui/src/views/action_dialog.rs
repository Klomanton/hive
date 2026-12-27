//! Overlay view of an action confirmation dialog (T74, spec §9.2, §12).

use hive_mod_api::FieldKind;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::action_dialog::{ActionDialog, ActionDialogState, FormField};
use crate::app::Message;
use crate::i18n;
use crate::style;

/// Renders the action confirmation dialog for the current dialog state.
pub fn view<'a>(dialog: &'a ActionDialog) -> Element<'a, Message> {
    let title = if dialog.spec.label.trim().is_empty() {
        i18n::action_dialog_title()
    } else {
        dialog.spec.label.as_str()
    };
    let header = row![
        text(title)
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        text(dialog.spec.id.clone())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let mut body = column![header].spacing(style::SPACE_SM).width(Length::Fill);

    match &dialog.state {
        ActionDialogState::Editing => {
            body = body.push(fields_section(dialog, true));
            body = body.push(
                row![
                    Space::new().width(Length::Fill),
                    ghost_button(i18n::action_dialog_cancel())
                        .on_press(Message::ActionDialogCancel),
                    primary_button(i18n::action_dialog_preview())
                        .on_press(Message::ActionDialogPreview),
                ]
                .spacing(style::SPACE_SM)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Previewing => {
            body = body.push(fields_section(dialog, false));
            body = body.push(payload_preview_section(dialog));
            body = body.push(
                row![
                    Space::new().width(Length::Fill),
                    ghost_button(i18n::action_dialog_cancel())
                        .on_press(Message::ActionDialogCancel),
                    primary_button(i18n::action_dialog_confirm())
                        .on_press(Message::ActionDialogConfirm),
                ]
                .spacing(style::SPACE_SM)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Submitting => {
            body = body.push(fields_section(dialog, false));
            body = body.push(payload_preview_section(dialog));
            body = body.push(
                row![
                    text(i18n::action_dialog_submitting())
                        .size(style::TEXT_SECONDARY)
                        .style(style::text_muted),
                    Space::new().width(Length::Fill),
                    ghost_button(i18n::action_dialog_cancel())
                        .on_press(Message::ActionDialogCancel),
                ]
                .spacing(style::SPACE_SM)
                .align_y(Alignment::Center),
            );
        }
        ActionDialogState::Done(message) => {
            body = body.push(
                text(i18n::action_dialog_done())
                    .size(style::TEXT_BODY)
                    .style(style::text_primary),
            );
            body = body.push(
                text(message.clone())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            );
            body = body.push(close_row());
        }
        ActionDialogState::Failed(reason) => {
            body = body.push(
                text(i18n::action_dialog_failed())
                    .size(style::TEXT_BODY)
                    .style(style::text_danger),
            );
            body = body.push(
                text(reason.clone())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_primary),
            );
            body = body.push(close_row());
        }
        ActionDialogState::Cancelled => {
            body = body.push(
                text(i18n::action_dialog_cancelled())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            );
            body = body.push(close_row());
        }
    }

    let panel = container(body)
        .padding(style::SPACE_LG)
        .width(Length::Fixed(460.0))
        .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(style::scrim)
        .into()
}

fn ghost_button(label: &'static str) -> iced::widget::Button<'static, Message> {
    button(text(label).size(style::TEXT_BODY))
        .padding([6.0, 10.0])
        .style(style::ghost_button)
}

fn primary_button(label: &'static str) -> iced::widget::Button<'static, Message> {
    button(text(label).size(style::TEXT_BODY))
        .padding([6.0, 12.0])
        .style(style::primary_button)
}

fn close_row<'a>() -> Element<'a, Message> {
    row![
        Space::new().width(Length::Fill),
        ghost_button(i18n::action_dialog_close()).on_press(Message::ActionDialogClose),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn fields_section<'a>(dialog: &'a ActionDialog, editable: bool) -> Element<'a, Message> {
    let mut section = column![subheading(i18n::action_dialog_fields())].spacing(style::SPACE_SM);
    if dialog.fields().is_empty() {
        return section
            .push(
                text(i18n::action_dialog_no_fields())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .into();
    }
    let mut fields = column![].spacing(style::SPACE_SM).width(Length::Fill);
    for field in dialog.fields() {
        fields = fields.push(field_control(field, editable));
    }
    section = section.push(
        scrollable(fields)
            .style(style::scrollable)
            .height(Length::Fixed(220.0)),
    );
    section.into()
}

fn field_control<'a>(field: &'a FormField, editable: bool) -> Element<'a, Message> {
    let label = if field.spec.label.trim().is_empty() {
        field.spec.id.as_str()
    } else {
        field.spec.label.as_str()
    };
    let mut heading = row![text(label)
        .size(style::TEXT_SECONDARY)
        .style(style::text_primary)]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    if field.spec.required {
        heading = heading.push(
            text(i18n::action_dialog_required())
                .size(style::TEXT_CAPTION)
                .style(style::text_warning),
        );
    }

    let control: Element<'a, Message> = match &field.spec.kind {
        FieldKind::Text => {
            if editable {
                let field_id = field.spec.id.clone();
                text_input(i18n::action_dialog_text_placeholder(), field.text.as_str())
                    .on_input(move |value| Message::ActionDialogTextChanged {
                        field: field_id.clone(),
                        value,
                    })
                    .on_submit(Message::ActionDialogPreview)
                    .padding([6.0, 10.0])
                    .size(style::TEXT_BODY)
                    .style(style::input)
                    .width(Length::Fill)
                    .into()
            } else if field.text.trim().is_empty() {
                text(i18n::action_dialog_no_value())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted)
                    .into()
            } else {
                text(field.text.clone())
                    .size(style::TEXT_BODY)
                    .style(style::text_primary)
                    .into()
            }
        }
        FieldKind::Duration => {
            if editable {
                let field_id = field.spec.id.clone();
                text_input(
                    i18n::action_dialog_duration_placeholder(),
                    field.text.as_str(),
                )
                .on_input(move |value| Message::ActionDialogTextChanged {
                    field: field_id.clone(),
                    value,
                })
                .on_submit(Message::ActionDialogPreview)
                .padding([6.0, 10.0])
                .size(style::TEXT_BODY)
                .style(style::input)
                .width(Length::Fill)
                .into()
            } else if field.text.trim().is_empty() {
                text(i18n::action_dialog_no_value())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted)
                    .into()
            } else {
                text(field.text.clone())
                    .size(style::TEXT_BODY)
                    .style(style::text_primary)
                    .into()
            }
        }
        FieldKind::Select { .. } => {
            let options = field.options();
            if editable {
                let mut buttons = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
                for (index, option) in options.iter().enumerate() {
                    let selected = field.selected == Some(index);
                    let field_id = field.spec.id.clone();
                    buttons = buttons.push(
                        button(text(option.clone()).size(style::TEXT_BODY))
                            .padding([4.0, 8.0])
                            .on_press(Message::ActionDialogSelect {
                                field: field_id,
                                index,
                            })
                            .style(style::sidebar_item(selected)),
                    );
                }
                buttons.into()
            } else {
                match field.selected.and_then(|index| options.get(index)) {
                    Some(option) => text(option.clone())
                        .size(style::TEXT_BODY)
                        .style(style::text_primary)
                        .into(),
                    None => text(i18n::action_dialog_no_selection())
                        .size(style::TEXT_SECONDARY)
                        .style(style::text_muted)
                        .into(),
                }
            }
        }
    };

    column![heading, control]
        .spacing(style::SPACE_XS)
        .width(Length::Fill)
        .into()
}

fn payload_preview_section<'a>(dialog: &'a ActionDialog) -> Element<'a, Message> {
    let mut section =
        column![subheading(i18n::action_dialog_payload_preview())].spacing(style::SPACE_XS);
    match dialog.payload_preview() {
        Ok(payload) => {
            let rendered =
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
            section = section.push(
                container(
                    text(rendered)
                        .size(style::TEXT_SECONDARY)
                        .font(style::FONT_MONO)
                        .style(style::text_primary),
                )
                .padding(style::SPACE_SM)
                .width(Length::Fill)
                .style(style::card),
            );
        }
        Err(reason) => {
            section = section.push(
                text(format!(
                    "{}: {reason}",
                    i18n::action_dialog_invalid_payload()
                ))
                .size(style::TEXT_SECONDARY)
                .style(style::text_danger),
            );
        }
    }
    section.into()
}

/// 15px semibold section heading.
fn subheading<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(style::TEXT_HEADING)
        .font(Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .style(style::text_primary)
        .into()
}
