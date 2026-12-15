//! History page: search, project/state filters and resumable past sessions (T11, spec §3 UC-7).

use std::collections::BTreeSet;
use std::fmt;

use hive_core::{SessionState, SessionSummary};
use iced::widget::{
    button, column, container, pick_list, row, scrollable, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use crate::app::Message;
use crate::history::HistoryView;
use crate::i18n;
use crate::sessions::StatusBadge;
use crate::views::{status, status_badge};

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

/// Wrapper so the state picker displays the localized badge labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StateChoice(SessionState);

impl fmt::Display for StateChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(status_badge::label(StatusBadge::from_state(self.0)))
    }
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
    let header = row![text(i18n::HISTORY_TITLE).size(18)].spacing(8);

    let search = text_input(i18n::HISTORY_SEARCH_PLACEHOLDER, history.search_query())
        .on_input(Message::HistorySearchChanged)
        .width(Length::Fill);

    let projects: Vec<String> = history
        .sessions()
        .iter()
        .map(|session| session.project_path.to_string_lossy().into_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let selected_project = history.project_filter().map(str::to_owned);
    let project_picker = pick_list(projects, selected_project, |project| {
        Message::HistoryProjectFilterChanged(Some(project))
    })
    .placeholder(i18n::HISTORY_ALL_PROJECTS)
    .width(220);

    let states: Vec<StateChoice> = STATES.iter().copied().map(StateChoice).collect();
    let selected_state = history.state_filter().map(StateChoice);
    let state_picker = pick_list(states, selected_state, |choice| {
        Message::HistoryStateFilterChanged(Some(choice.0))
    })
    .placeholder(i18n::HISTORY_ALL_STATES)
    .width(140);

    let clear = button(text(i18n::HISTORY_CLEAR_FILTERS))
        .on_press(Message::ClearHistoryFilters)
        .style(button::secondary);

    let filters = row![search, project_picker, state_picker, clear]
        .spacing(6)
        .align_y(Alignment::Center);

    let mut entries = column![].spacing(6).width(Length::Fill);
    if history.entries().is_empty() {
        entries = entries.push(
            container(text(history.empty_text()))
                .padding(8)
                .style(container::rounded_box),
        );
    } else {
        for entry in history.entries() {
            entries = entries.push(entry_row(entry));
        }
    }

    let mut page = column![header, filters].spacing(10);
    if let Some(status_line) = status_line {
        page = page.push(status::view(status_line, details, details_open));
    }
    page = page.push(scrollable(entries).height(Length::Fill));

    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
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
        meta.push(format!("{}: {preset}", i18n::HISTORY_PRESET_LABEL));
    }
    if let Some(model) = entry
        .model
        .as_deref()
        .filter(|model| !model.trim().is_empty())
    {
        meta.push(format!("{}: {model}", i18n::MODEL_LABEL));
    }

    let header = row![
        text(title).size(14),
        status_badge::view(StatusBadge::from_state(entry.state)),
        Space::new().width(Length::Fill),
        button(text(i18n::HISTORY_OPEN_ENTRY))
            .on_press(Message::OpenHistoryEntry(entry.id.as_str().to_owned()))
            .style(button::primary),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let meta_row = row![
        text(entry.id.as_str()).size(11),
        text(entry.project_path.display().to_string()).size(11),
        text(meta.join(" · ")).size(11),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let mut content = column![header, meta_row].spacing(4).width(Length::Fill);
    if entry.state == SessionState::Error {
        if let Some(reason) = entry
            .last_error
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
        {
            let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
            content = content.push(text(reason).size(11));
        }
    }

    container(content)
        .padding(8)
        .width(Length::Fill)
        .style(container::rounded_box)
        .into()
}
