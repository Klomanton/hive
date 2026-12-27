//! Session header above the workspace tab strip (wave U3b).
//!
//! The header is a fixed 50 px band: a 49 px row on the application background plus a 1 px
//! bottom divider. With an active session it shows the title, status pill, model/preset meta
//! and the context-panel toggle and close icon buttons; without one it shows the muted
//! "no session selected" placeholder and no controls.

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, row, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::{Message, SESSION_HEADER_HEIGHT};
use crate::i18n;
use crate::icons;
use crate::sessions::{SessionTab, SessionTabs};
use crate::style;
use crate::views::{session_tabs, status_badge};

/// Maximum number of title characters shown in the session header before truncation.
pub const HEADER_TITLE_MAX: usize = 40;

/// Width and height of the square icon buttons on the right side of the header.
pub const HEADER_ICON_BUTTON: f32 = 30.0;

/// Renders the session header for `tabs` using the configured default model and preset.
///
/// `context_open` drives the active look of the context-panel toggle. The returned element is
/// owned/static: all borrowed strings are copied into the widgets.
pub fn view(
    tabs: &SessionTabs,
    model: &str,
    preset: &str,
    context_open: bool,
) -> Element<'static, Message> {
    let active = tabs
        .active()
        .and_then(|id| tabs.tabs().iter().find(|tab| tab.id == id));

    let content = match active {
        Some(tab) => active_row(tab, model, preset, context_open),
        None => placeholder_row(),
    };

    let bar = container(content)
        .width(Length::Fill)
        .padding([0.0, style::SPACE_LG])
        .style(style::header);

    let divider = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::divider);

    column![bar, divider]
        .width(Length::Fill)
        .height(Length::Fixed(SESSION_HEADER_HEIGHT))
        .spacing(0)
        .into()
}

/// Formatting of the header meta line: `model · preset <preset>` with the `not set`
/// placeholder for an empty model and the preset part omitted when no preset is configured.
pub fn meta_text(model: &str, preset: &str) -> String {
    let model = model.trim();
    let model_part = if model.is_empty() {
        i18n::context_not_set().to_owned()
    } else {
        model.to_owned()
    };
    let preset = preset.trim();
    if preset.is_empty() {
        model_part
    } else {
        format!(
            "{model_part} · {} {preset}",
            i18n::session_header_meta_preset()
        )
    }
}

fn active_row(
    tab: &SessionTab,
    model: &str,
    preset: &str,
    context_open: bool,
) -> Element<'static, Message> {
    let title = session_tabs::truncate_title(&tab.title, HEADER_TITLE_MAX);
    let meta = meta_text(model, preset);
    // The title/meta column takes whatever width is left after the fixed-width controls and
    // clips its single-line text, so the two icon buttons on the right never get squeezed.
    let info = column![
        row![
            container(
                text(title)
                    .size(style::TEXT_HEADING)
                    .font(semibold())
                    .style(style::text_primary)
                    .wrapping(Wrapping::None)
            )
            .width(Length::Fill)
            .clip(true),
            status_badge::view(tab.badge),
        ]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        container(
            text(meta)
                .size(style::TEXT_CAPTION)
                .style(style::text_muted)
                .wrapping(Wrapping::None)
        )
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(style::SPACE_XS)
    .width(Length::Fill);

    let right = row![
        icon_toggle(
            icons::panel_right(),
            Message::ToggleContextPanel,
            context_open,
        ),
        ghost_icon_button(icons::x(), Message::RequestCloseTab(tab.id.clone())),
    ]
    .spacing(style::SPACE_XS)
    .align_y(Alignment::Center);

    row![container(info).width(Length::Fill).clip(true), right,]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(SESSION_HEADER_HEIGHT - 1.0))
        .into()
}

fn placeholder_row() -> Element<'static, Message> {
    row![
        text(i18n::session_placeholder())
            .size(style::TEXT_SECONDARY)
            .style(style::text_muted),
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fixed(SESSION_HEADER_HEIGHT - 1.0))
    .into()
}

fn icon_toggle(icon: icons::Icon, message: Message, active: bool) -> Element<'static, Message> {
    let icon = icon.size(style::TEXT_BODY).style(if active {
        style::text_primary
    } else {
        style::text_muted
    });
    button(container(icon).center(Length::Fill))
        .on_press(message)
        .width(Length::Fixed(HEADER_ICON_BUTTON))
        .height(Length::Fixed(HEADER_ICON_BUTTON))
        .padding(0)
        .style(style::nav_tab(active))
        .into()
}

fn ghost_icon_button(icon: icons::Icon, message: Message) -> Element<'static, Message> {
    let icon = icon.size(style::TEXT_BODY).style(style::text_muted);
    button(container(icon).center(Length::Fill))
        .on_press(message)
        .width(Length::Fixed(HEADER_ICON_BUTTON))
        .height(Length::Fixed(HEADER_ICON_BUTTON))
        .padding(0)
        .style(style::ghost_button)
        .into()
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}
