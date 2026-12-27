//! Right-hand session context panel (wave U3b).
//!
//! A fixed [`CONTEXT_PANEL_WIDTH`] column on the sidebar surface with a 1 px left divider and
//! vertically scrollable cards: "Session" (status, model, preset, session id, directory,
//! console attachment and active subscription when present) and "Actions" (new session, open
//! terminal, history, close session). All values come from real [`App`] state through
//! [`SessionContextData`], whose builder is pure and covered by tests without widgets.

use std::path::{Path, PathBuf};

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{alignment, font, Alignment, Element, Font, Length};

use crate::app::{App, Message, CONTEXT_PANEL_WIDTH};
use crate::i18n;
use crate::icons;
use crate::sessions::StatusBadge;
use crate::style;
use crate::views::status_badge;

/// Height of one action row inside the "Actions" card (32 px, within the 32-34 px guide).
pub const ACTION_ROW_HEIGHT: f32 = 32.0;

/// Pure inputs for [`SessionContextData::from_fields`].
#[derive(Debug)]
pub struct SessionContextFields<'a> {
    pub badge: StatusBadge,
    pub model: &'a str,
    pub preset: &'a str,
    pub session_id: Option<&'a str>,
    pub directory: Option<&'a Path>,
    pub console_connected: bool,
    pub subscription: Option<String>,
    pub home: Option<&'a Path>,
}

/// Exact values displayed by the session context panel, built from [`App`] fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionContextData {
    pub badge: StatusBadge,
    pub status_label: String,
    pub model: String,
    pub preset: String,
    pub session_id: Option<String>,
    pub directory: Option<String>,
    pub console_connected: bool,
    pub subscription: Option<String>,
}

impl SessionContextData {
    /// Builds the view model from the pure field bundle.
    pub fn from_fields(fields: SessionContextFields<'_>) -> Self {
        Self {
            badge: fields.badge,
            status_label: status_badge::label(fields.badge).to_owned(),
            model: value_or_not_set(fields.model),
            preset: value_or_not_set(fields.preset),
            session_id: fields.session_id.map(str::to_owned),
            directory: fields.directory.map(|path| shorten_home(path, fields.home)),
            console_connected: fields.console_connected,
            subscription: fields.subscription,
        }
    }

    /// Builds the view model from the active session of `app`, or `None` when no session is
    /// active.
    pub fn from_app(app: &App) -> Option<Self> {
        let tabs = app.session_tabs();
        let active = tabs.active()?;
        let tab = tabs.tabs().iter().find(|tab| tab.id == active)?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Some(Self::from_fields(SessionContextFields {
            badge: tab.badge,
            model: &app.config().general.default_model,
            preset: &app.config().general.default_preset,
            session_id: Some(active),
            directory: app.active_project(),
            console_connected: app
                .active_console()
                .is_some_and(|console| console.attached && console.alive),
            subscription: app.subs_view().active_label(),
            home: home.as_deref(),
        }))
    }
}

/// Actions offered by the context panel; the labels and target messages are pure data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAction {
    NewSession,
    OpenTerminal,
    History,
    CloseSession,
}

impl ContextAction {
    /// All actions in display order.
    pub const ALL: [ContextAction; 4] = [
        ContextAction::NewSession,
        ContextAction::OpenTerminal,
        ContextAction::History,
        ContextAction::CloseSession,
    ];

    /// Localized row label.
    pub fn label(self) -> &'static str {
        match self {
            ContextAction::NewSession => i18n::context_action_new_session(),
            ContextAction::OpenTerminal => i18n::context_action_terminal(),
            ContextAction::History => i18n::context_action_history(),
            ContextAction::CloseSession => i18n::context_action_close_session(),
        }
    }

    /// 14 px Lucide icon for the action row.
    pub fn icon(self) -> icons::Icon {
        match self {
            ContextAction::NewSession => icons::plus(),
            ContextAction::OpenTerminal => icons::terminal(),
            ContextAction::History => icons::history(),
            ContextAction::CloseSession => icons::x(),
        }
    }

    /// Message dispatched when the row is pressed; closing needs an active session id.
    pub fn message(self, session_id: Option<&str>) -> Option<Message> {
        match self {
            ContextAction::NewSession => Some(Message::NewSession),
            ContextAction::OpenTerminal => Some(Message::OpenTerminal),
            ContextAction::History => Some(Message::OpenHistory),
            ContextAction::CloseSession => {
                session_id.map(|id| Message::RequestCloseTab(id.to_owned()))
            }
        }
    }
}

/// Replaces a `$HOME` path prefix with `~`; other paths are returned unchanged.
pub fn shorten_home(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home {
        if !home.as_os_str().is_empty() {
            if let Ok(rest) = path.strip_prefix(home) {
                if rest.as_os_str().is_empty() {
                    return "~".to_owned();
                }
                return format!("~/{}", rest.display());
            }
        }
    }
    path.display().to_string()
}

fn value_or_not_set(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        i18n::context_not_set().to_owned()
    } else {
        value.to_owned()
    }
}

/// Renders the right-hand session context panel for `data` and its 1 px left divider.
pub fn view(data: SessionContextData) -> Element<'static, Message> {
    let SessionContextData {
        badge,
        status_label,
        model,
        preset,
        session_id,
        directory,
        console_connected,
        subscription,
    } = data;

    let status_value = container(
        text(status_label)
            .size(style::TEXT_MIN)
            .style(style::text_primary),
    )
    .padding([2.0, 6.0])
    .style(status_badge::pill(badge))
    .into();

    let console_value = if console_connected {
        i18n::context_console_connected()
    } else {
        i18n::context_console_disconnected()
    };

    let session_id_value = session_id
        .clone()
        .unwrap_or_else(|| i18n::context_not_set().to_owned());
    let directory_value = directory
        .clone()
        .unwrap_or_else(|| i18n::context_not_set().to_owned());

    let mut session_rows = column![
        section_heading(i18n::context_session_title()),
        value_row(i18n::context_status_label(), status_value),
        value_row(i18n::context_model_label(), plain_value(model)),
        value_row(i18n::context_preset_label(), plain_value(preset)),
        value_row(
            i18n::context_session_id_label(),
            mono_value(session_id_value),
        ),
        value_row(i18n::context_directory_label(), mono_value(directory_value)),
        value_row(
            i18n::context_console_label(),
            plain_value(console_value.to_owned()),
        ),
    ]
    .spacing(style::SPACE_SM)
    .width(Length::Fill);

    if let Some(subscription) = subscription {
        session_rows = session_rows.push(value_row(
            i18n::context_subscription_label(),
            mono_value(subscription),
        ));
    }

    let session_card = container(session_rows)
        .width(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::card);

    let mut actions = column![section_heading(i18n::context_actions_title())]
        .spacing(style::SPACE_SM)
        .width(Length::Fill);
    for action in ContextAction::ALL {
        if let Some(message) = action.message(session_id.as_deref()) {
            actions = actions.push(action_row(action, message));
        }
    }
    let actions_card = container(actions)
        .width(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::card);

    let content = column![session_card, actions_card]
        .spacing(style::SPACE_MD)
        .width(Length::Fill);

    let scroll = scrollable(
        container(content)
            .width(Length::Fill)
            .padding(style::SPACE_MD),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(style::scrollable);

    let panel = container(scroll)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::context_panel);

    let divider = container(Space::new().width(Length::Fixed(1.0)).height(Length::Fill))
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(style::divider);

    row![divider, panel]
        .width(Length::Fixed(CONTEXT_PANEL_WIDTH))
        .height(Length::Fill)
        .spacing(0)
        .into()
}

fn section_heading(label: &'static str) -> Element<'static, Message> {
    text(label.to_uppercase())
        .size(style::TEXT_CAPTION)
        .font(semibold())
        .style(style::text_muted)
        .into()
}

fn value_row(label: &'static str, value: Element<'static, Message>) -> Element<'static, Message> {
    row![
        text(label)
            .size(style::TEXT_CAPTION)
            .style(style::text_secondary),
        container(value)
            .width(Length::Fill)
            .align_x(alignment::Horizontal::Right),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn plain_value(value: String) -> Element<'static, Message> {
    text(value)
        .size(style::TEXT_SECONDARY)
        .style(style::text_primary)
        .into()
}

fn mono_value(value: String) -> Element<'static, Message> {
    text(value)
        .size(style::TEXT_CAPTION)
        .font(style::FONT_MONO)
        .style(style::text_primary)
        .into()
}

fn action_row(action: ContextAction, message: Message) -> Element<'static, Message> {
    let content = row![
        action
            .icon()
            .size(style::TEXT_BODY)
            .style(style::text_muted),
        text(action.label())
            .size(style::TEXT_SECONDARY)
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .height(Length::Fixed(ACTION_ROW_HEIGHT));

    button(
        container(content)
            .width(Length::Fill)
            .padding([0.0, style::SPACE_SM]),
    )
    .on_press(message)
    .width(Length::Fill)
    .height(Length::Fixed(ACTION_ROW_HEIGHT))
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
