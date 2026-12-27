//! History page: search, project/state filters and resumable past sessions (T11, spec §3 UC-7).

use hive_core::{SessionState, SessionSummary};
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::history::HistoryView;
use crate::i18n;
use crate::select::SelectKind;
use crate::sessions::StatusBadge;
use crate::style;
use crate::views::{empty, select, status, status_badge};

/// All session states offered by the state filter, in display order.
const STATES: &[SessionState] = &[
    SessionState::Created,
    SessionState::Queued,
    SessionState::Starting,
    SessionState::Idle,
    SessionState::Running,
    SessionState::WaitingUser,
    SessionState::Compacting,
    SessionState::Done,
    SessionState::Error,
    SessionState::Stopped,
    SessionState::Interrupted,
];

/// All state-filter choices in display order with their localized badge labels.
pub fn state_filter_options() -> Vec<(SessionState, &'static str)> {
    STATES
        .iter()
        .copied()
        .map(|state| (state, status_badge::label(StatusBadge::from_state(state))))
        .collect()
}

/// Primary action of the history empty state: start a new session.
pub fn empty_primary() -> (&'static str, Message) {
    (i18n::new_session_label(), Message::NewSession)
}

/// Secondary action of the history empty state: clear search and filters.
pub fn empty_secondary() -> (&'static str, Message) {
    (i18n::history_clear_filters(), Message::ClearHistoryFilters)
}

/// Renders the history page with its filters, status line and entry list.
pub fn view<'a>(history: &'a HistoryView, status_line: Option<&'a str>) -> Element<'a, Message> {
    view_with_details(history, status_line, None, false)
}

/// Renders the history page with the status line and optional expandable error details.
pub fn view_with_details<'a>(
    history: &'a HistoryView,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    let header = row![heading(i18n::history_title())].spacing(style::SPACE_SM);

    let search = text_input(i18n::history_search_placeholder(), history.search_query())
        .on_input(Message::HistorySearchChanged)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::Fill);

    let selected_project = history.project_filter();
    let project_label = selected_project.unwrap_or(i18n::history_all_projects());
    let project_picker = select::field(
        project_label,
        selected_project.is_none(),
        Length::Fixed(220.0),
        Message::OpenSelect(SelectKind::HistoryProject),
    );

    let selected_state = history.state_filter();
    let state_label = selected_state
        .map(|state| status_badge::label(StatusBadge::from_state(state)))
        .unwrap_or(i18n::history_all_states());
    let state_picker = select::field(
        state_label,
        selected_state.is_none(),
        Length::Fixed(160.0),
        Message::OpenSelect(SelectKind::HistoryState),
    );

    let clear = button(text(i18n::history_clear_filters()).size(style::TEXT_BODY))
        .on_press(Message::ClearHistoryFilters)
        .padding([6.0, 10.0])
        .style(style::ghost_button);

    let filters = row![search, project_picker, state_picker, clear]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center);

    let mut page = column![header, filters].spacing(style::SPACE_SM);
    if let Some(status_line) = status_line {
        page = page.push(status::view(status_line, details, details_open));
    }

    if history.entries().is_empty() {
        let (primary_label, primary_message) = empty_primary();
        let (secondary_label, secondary_message) = empty_secondary();
        page = page.push(empty::view(
            i18n::empty_history_title(),
            history.empty_text(),
            Some((primary_label, primary_message)),
            Some((secondary_label, secondary_message)),
            &[],
        ));
    } else {
        let mut entries = column![].spacing(style::SPACE_SM).width(Length::Fill);
        for entry in history.entries() {
            entries = entries.push(entry_row(entry));
        }
        page = page.push(
            scrollable(entries)
                .style(style::scrollable)
                .height(Length::Fill),
        );
    }

    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::panel)
        .into()
}

fn entry_row(entry: &SessionSummary) -> Element<'_, Message> {
    let title = entry
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or(entry.id.as_str());

    let mut meta = Vec::new();
    if let Some(preset) = entry
        .preset
        .as_deref()
        .filter(|preset| !preset.trim().is_empty())
    {
        meta.push(format!("{}: {preset}", i18n::history_preset_label()));
    }
    if let Some(model) = entry
        .model
        .as_deref()
        .filter(|model| !model.trim().is_empty())
    {
        meta.push(format!("{}: {model}", i18n::model_label()));
    }

    let header = row![
        text(title)
            .size(style::TEXT_SECONDARY)
            .style(style::text_primary),
        status_badge::view(StatusBadge::from_state(entry.state)),
        Space::new().width(Length::Fill),
        button(text(i18n::history_open_entry()).size(style::TEXT_BODY))
            .on_press(Message::OpenHistoryEntry(entry.id.as_str().to_owned()))
            .padding([4.0, 8.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let meta_row = row![
        text(entry.id.as_str())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
        text(entry.project_path.display().to_string())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
        text(meta.join(" · "))
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let mut content = column![header, meta_row]
        .spacing(style::SPACE_XS)
        .width(Length::Fill);
    if entry.state == SessionState::Error {
        if let Some(reason) = entry
            .last_error
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
        {
            let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
            content = content.push(
                text(reason)
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_danger),
            );
        }
    }

    container(content)
        .padding([style::SPACE_SM, style::SPACE_MD])
        .width(Length::Fill)
        .style(style::card)
        .into()
}

/// 16px semibold page section heading in the primary foreground color.
fn heading<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(style::TEXT_TITLE)
        .font(Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .style(style::text_primary)
        .into()
}
