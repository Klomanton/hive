//! Keyboard shortcuts help overlay (Ctrl+/, wave U2b).

use iced::widget::{column, container, row, text};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::style;

/// One shortcut row: key chip plus localized description.
struct Shortcut {
    keys: &'static str,
    description: fn() -> &'static str,
}

const SHORTCUTS: [Shortcut; 9] = [
    Shortcut {
        keys: "Ctrl+N",
        description: i18n::shortcuts_new_session,
    },
    Shortcut {
        keys: "Ctrl+P",
        description: i18n::shortcuts_project_palette,
    },
    Shortcut {
        keys: "Ctrl+K",
        description: i18n::shortcuts_command_palette,
    },
    Shortcut {
        keys: "Ctrl+Tab",
        description: i18n::shortcuts_next_tab,
    },
    Shortcut {
        keys: "Ctrl+W",
        description: i18n::shortcuts_close_tab,
    },
    Shortcut {
        keys: "Ctrl+/",
        description: i18n::shortcuts_shortcuts,
    },
    Shortcut {
        keys: "Esc",
        description: i18n::shortcuts_close_dialog,
    },
    Shortcut {
        keys: "Shift+PageUp/PageDown",
        description: i18n::shortcuts_scroll_console,
    },
    Shortcut {
        keys: "Ctrl+V",
        description: i18n::shortcuts_paste,
    },
];

/// Renders the keyboard shortcuts overlay.
pub fn view<'a>() -> Element<'a, Message> {
    let header = text(i18n::shortcuts_title())
        .size(style::TEXT_HEADING)
        .font(semibold())
        .style(style::text_primary);

    let mut rows = column![].spacing(style::SPACE_SM).width(Length::Fill);
    for shortcut in &SHORTCUTS {
        rows = rows.push(shortcut_row(shortcut.keys, (shortcut.description)()));
    }

    let footer = text(i18n::shortcuts_footer())
        .size(style::TEXT_MIN)
        .style(style::text_muted);

    let panel = container(
        column![header, rows, footer]
            .spacing(style::SPACE_MD)
            .width(Length::Fill),
    )
    .padding(style::SPACE_LG)
    .max_width(520.0)
    .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48.0)
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}

fn shortcut_row<'a>(keys: &'a str, description: &'a str) -> Element<'a, Message> {
    row![
        container(
            text(keys)
                .size(style::TEXT_MIN)
                .font(style::FONT_MONO)
                .style(style::text_secondary),
        )
        .padding([2.0, 6.0])
        .style(style::status_chip),
        text(description)
            .size(style::TEXT_SECONDARY)
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_MD)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}
