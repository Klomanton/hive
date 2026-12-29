//! Modal dialog for GUI-driven hive updates: notice, install progress, restart and errors.

use iced::widget::{button, column, container, row, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::style;
use crate::updater::{InstallPhase, UpdateState};

fn header<'a>() -> Element<'a, Message> {
    text(i18n::update_dialog_title())
        .size(style::TEXT_TITLE)
        .font(Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .style(style::text_primary)
        .into()
}

fn body_line<'a>(content: String) -> Element<'a, Message> {
    text(content)
        .size(style::TEXT_SECONDARY)
        .style(style::text_primary)
        .into()
}

fn release_notes_button<'a>(latest: &str) -> Element<'a, Message> {
    let release_url = format!("https://github.com/Klomanton/hive/releases/tag/v{latest}");
    button(text(i18n::update_release_notes()).size(style::TEXT_BODY))
        .on_press(Message::LinkClicked(release_url))
        .padding([6.0, 12.0])
        .style(style::secondary_button)
        .into()
}

fn close_button<'a>() -> Element<'a, Message> {
    button(text(i18n::update_close()).size(style::TEXT_BODY))
        .on_press(Message::CloseUpdateDialog)
        .padding([6.0, 12.0])
        .style(style::ghost_button)
        .into()
}

fn primary_button<'a>(label: &'a str, message: Message) -> Element<'a, Message> {
    button(text(label).size(style::TEXT_BODY))
        .on_press(message)
        .padding([6.0, 12.0])
        .style(style::primary_button)
        .into()
}

fn phase_text(phase: InstallPhase) -> &'static str {
    match phase {
        InstallPhase::Downloading => i18n::update_installing_downloading(),
        InstallPhase::Installing => i18n::update_installing_files(),
        InstallPhase::Restarting => i18n::update_installing_restarting(),
    }
}

fn footer<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut row = row![Space::new().width(Length::Fill)]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center);
    for item in items {
        row = row.push(item);
    }
    row.into()
}

fn panel<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    let panel = container(content)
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

fn available_panel<'a>(latest: &'a str) -> Element<'a, Message> {
    let body = body_line(i18n::update_dialog_body(latest, hive_core::VERSION));
    let buttons = footer(vec![
        release_notes_button(latest),
        close_button(),
        primary_button(i18n::update_install_button(), Message::InstallUpdate),
    ]);
    panel(
        column![header(), body, buttons]
            .spacing(style::SPACE_MD)
            .width(Length::Fill)
            .into(),
    )
}

fn installing_panel<'a>(latest: &'a str, phase: InstallPhase) -> Element<'a, Message> {
    let body = body_line(i18n::update_dialog_body(latest, hive_core::VERSION));
    let progress = text(phase_text(phase))
        .size(style::TEXT_SECONDARY)
        .style(style::text_accent);
    let close = button(text(i18n::update_close()).size(style::TEXT_BODY))
        .padding([6.0, 12.0])
        .style(style::ghost_button);
    panel(
        column![header(), body, progress, footer(vec![close.into()])]
            .spacing(style::SPACE_MD)
            .width(Length::Fill)
            .into(),
    )
}

fn installed_panel<'a>(latest: &'a str) -> Element<'a, Message> {
    let body = body_line(i18n::update_installed_body(latest));
    let buttons = footer(vec![
        close_button(),
        primary_button(i18n::update_restart_button(), Message::RestartApp),
    ]);
    panel(
        column![header(), body, buttons]
            .spacing(style::SPACE_MD)
            .width(Length::Fill)
            .into(),
    )
}

fn failed_panel<'a>(latest: &'a str, message: &'a str) -> Element<'a, Message> {
    let body = body_line(i18n::update_dialog_body(latest, hive_core::VERSION));
    let error = text(i18n::update_install_failed_body(message))
        .size(style::TEXT_SECONDARY)
        .style(style::text_danger);
    let buttons = footer(vec![
        release_notes_button(latest),
        close_button(),
        primary_button(i18n::update_retry_button(), Message::InstallUpdate),
    ]);
    panel(
        column![header(), body, error, buttons]
            .spacing(style::SPACE_MD)
            .width(Length::Fill)
            .into(),
    )
}

/// Renders the update dialog for the current update/install state.
pub fn view<'a>(state: &'a UpdateState) -> Element<'a, Message> {
    match state {
        UpdateState::Available { latest } => available_panel(latest),
        UpdateState::Installing { latest, phase } => installing_panel(latest, *phase),
        UpdateState::Installed { latest } => installed_panel(latest),
        UpdateState::InstallFailed { latest, message } => failed_panel(latest, message),
        // Unexpected/missing states (Idle, Checking, UpToDate, Failed) have no dialog to show:
        // render a neutral empty container instead of a misleading partial panel.
        _ => container(Space::new())
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into(),
    }
}
