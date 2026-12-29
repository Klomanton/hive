//! Settings overlay: interface language, theme preset, default model, default preset,
//! concurrent session limit and update checks (spec §12).

use hive_core::{Language, ThemePreset};
use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::select::SelectKind;
use crate::settings::SettingsDraft;
use crate::style;
use crate::updater::UpdateState;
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

/// Renders the settings modal overlay with language, theme, model, preset, concurrency and update
/// fields.
pub fn view<'a>(draft: &'a SettingsDraft, update: &UpdateState) -> Element<'a, Message> {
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

    let concurrency_control = column![
        text_input(
            i18n::settings_concurrency_placeholder(),
            draft.max_concurrent_sessions(),
        )
        .on_input(Message::SettingsConcurrencyChanged)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::Fixed(180.0)),
        text(i18n::settings_concurrency_hint())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_XS)
    .width(Length::Fill);
    let concurrency_field = field(
        i18n::settings_concurrency_label(),
        concurrency_control.into(),
    );

    let update_status = match update {
        UpdateState::Idle => None,
        UpdateState::Checking => Some(i18n::update_status_checking().to_owned()),
        UpdateState::UpToDate { latest } => Some(i18n::update_status_up_to_date(latest)),
        UpdateState::Available { latest } => Some(i18n::update_status_available(latest)),
        UpdateState::Failed => Some(i18n::update_status_failed().to_owned()),
        UpdateState::Installing { .. } => Some(i18n::update_status_installing().to_owned()),
        UpdateState::Installed { latest } => Some(i18n::update_status_installed(latest)),
        UpdateState::InstallFailed { .. } => Some(i18n::update_status_install_failed().to_owned()),
    };
    let check_label = text(i18n::update_check_button()).size(style::TEXT_BODY);
    let check_button = if matches!(
        update,
        UpdateState::Checking | UpdateState::Installing { .. }
    ) {
        button(check_label)
            .padding([6.0, 10.0])
            .style(style::secondary_button)
    } else {
        button(check_label)
            .on_press(Message::CheckUpdates)
            .padding([6.0, 10.0])
            .style(style::secondary_button)
    };
    let mut update_actions = row![check_button]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center);
    if matches!(update, UpdateState::Available { .. }) {
        update_actions = update_actions.push(
            button(text(i18n::update_install_button()).size(style::TEXT_BODY))
                .on_press(Message::InstallUpdate)
                .padding([6.0, 10.0])
                .style(style::primary_button),
        );
    } else if matches!(update, UpdateState::InstallFailed { .. }) {
        update_actions = update_actions.push(
            button(text(i18n::update_retry_button()).size(style::TEXT_BODY))
                .on_press(Message::InstallUpdate)
                .padding([6.0, 10.0])
                .style(style::primary_button),
        );
    }
    let mut updates = column![
        text(i18n::settings_updates_title())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        text(i18n::settings_version(hive_core::VERSION))
            .size(style::TEXT_SECONDARY)
            .style(style::text_secondary),
    ]
    .spacing(style::SPACE_XS)
    .width(Length::Fill);
    if let Some(status) = update_status {
        updates = updates.push(text(status).size(style::TEXT_SECONDARY).style(
            if matches!(
                update,
                UpdateState::Failed | UpdateState::InstallFailed { .. }
            ) {
                style::text_danger
            } else if matches!(
                update,
                UpdateState::Available { .. } | UpdateState::Installed { .. }
            ) {
                style::text_accent
            } else {
                style::text_muted
            },
        ));
    }
    updates = updates.push(update_actions);
    let updates_block = container(updates)
        .padding(style::SPACE_MD)
        .width(Length::Fill)
        .style(style::card);

    let mut body = column![
        header,
        field(i18n::settings_language_label(), language_field),
        field(i18n::settings_theme_label(), theme_field),
        field(i18n::settings_model_label(), model_field),
        field(i18n::settings_preset_label(), preset_field),
        concurrency_field,
        updates_block,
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
