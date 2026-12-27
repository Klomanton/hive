//! Settings overlay: interface language, theme preset, default model and default preset (spec §12).

use hive_core::{Language, ThemePreset};
use iced::widget::{button, column, container, row, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::select::SelectKind;
use crate::settings::SettingsDraft;
use crate::style;
use crate::views::select;

fn field<'a>(label: &'a str, control: Element<'a, Message>) -> Element<'a, Message> {
    column![
        text(label)
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
        control
    ]
    .spacing(style::SPACE_XS)
    .width(Length::Fill)
    .into()
}

/// Renders the settings modal overlay with language, theme, model and preset fields.
pub fn view<'a>(draft: &'a SettingsDraft) -> Element<'a, Message> {
    let header = row![
        text(i18n::settings_title())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CloseSettings)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let language_label = match draft.language() {
        Language::En => i18n::language_english(),
        Language::Ru => i18n::language_russian(),
    };
    let language_field = select::field(
        language_label,
        false,
        Length::Fill,
        Message::OpenSelect(SelectKind::SettingsLanguage),
    );

    let theme_label = match draft.theme_preset() {
        ThemePreset::Calm => i18n::theme_calm(),
        ThemePreset::Neon => i18n::theme_orca_neon(),
    };
    let theme_field = select::field(
        theme_label,
        false,
        Length::Fill,
        Message::OpenSelect(SelectKind::SettingsThemePreset),
    );

    let model_placeholder = draft.default_model().is_empty();
    let model_label = if model_placeholder {
        i18n::settings_model_placeholder()
    } else {
        draft.default_model()
    };
    let model_field = select::field(
        model_label,
        model_placeholder,
        Length::Fill,
        Message::OpenSelect(SelectKind::SettingsModel),
    );

    let preset_label = if draft.default_preset().is_empty() {
        i18n::settings_preset_none()
    } else {
        draft.default_preset()
    };
    let preset_field = select::field(
        preset_label,
        false,
        Length::Fill,
        Message::OpenSelect(SelectKind::SettingsPreset),
    );

    let mut body = column![
        header,
        field(i18n::settings_language_label(), language_field),
        field(i18n::settings_theme_label(), theme_field),
        field(i18n::settings_model_label(), model_field),
        field(i18n::settings_preset_label(), preset_field),
        text(i18n::settings_new_sessions_hint())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_MD)
    .width(Length::Fill);

    if let Some(error) = draft.error() {
        body = body.push(
            text(error)
                .size(style::TEXT_SECONDARY)
                .style(style::text_danger),
        );
    }

    let footer = row![
        button(text(i18n::save()).size(style::TEXT_BODY))
            .on_press(Message::SettingsSave)
            .padding([6.0, 12.0])
            .style(style::primary_button),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CloseSettings)
            .padding([6.0, 12.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    body = body.push(footer);

    let panel = container(body)
        .padding(style::SPACE_LG)
        .max_width(520.0)
        .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}
