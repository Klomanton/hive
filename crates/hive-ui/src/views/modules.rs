//! Universal source-module tab view (T73, spec §9.1–9.3, §12).
//!
//! Renders one [`ModuleTab`] or a row of module tabs with filters, grouped item rows, per-item
//! action buttons and the run-agent control. All data comes from the universal module
//! model: nothing here branches on a concrete module id.

use hive_mod_api::ItemDetail;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Color, Element, Length};

use crate::app::Message;
use crate::i18n;
use crate::modules::{ItemRow, ModuleTab, ModuleTabState};
use crate::views::status;

/// Renders a single module tab without an app status line or item detail.
pub fn view<'a>(tab: &'a ModuleTab) -> Element<'a, Message> {
    view_with_detail(tab, None, None, false, None)
}

/// Renders a single module tab with an optional status line and expandable details.
pub fn view_with_status<'a>(
    tab: &'a ModuleTab,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    view_with_detail(tab, status_line, details, details_open, None)
}

/// Renders a single module tab including the selected item detail panel, when any.
pub fn view_with_detail<'a>(
    tab: &'a ModuleTab,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
    detail: Option<&'a ItemDetail>,
) -> Element<'a, Message> {
    let page = tab_content(tab, detail);
    let mut layout = column![page].spacing(8);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }
    container(layout)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
        .into()
}

/// Renders the module page: module tabs at the top and the active tab body below.
pub fn view_tabs<'a>(
    tabs: &'a [ModuleTab],
    active: Option<&'a str>,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
    detail: Option<&'a ItemDetail>,
) -> Element<'a, Message> {
    let mut layout = column![text(i18n::MODULES_TITLE).size(18)].spacing(8);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }

    if tabs.is_empty() {
        layout = layout.push(
            container(text(i18n::MODULES_EMPTY).size(12))
                .padding(8)
                .width(Length::Fill)
                .style(container::rounded_box),
        );
    } else {
        let active_tab = active
            .and_then(|active| tabs.iter().find(|tab| tab.module_id == active))
            .or_else(|| tabs.first());
        let mut tab_row = row![].spacing(6).align_y(Alignment::Center);
        for tab in tabs {
            let is_active = active_tab
                .map(|current| current.module_id == tab.module_id)
                .unwrap_or(false);
            let mut label = tab.display_name.clone();
            match &tab.state {
                ModuleTabState::Error(_) => label.push_str(i18n::MODULES_TAB_ERROR_SUFFIX),
                ModuleTabState::Disabled => label.push_str(i18n::MODULES_TAB_DISABLED_SUFFIX),
                ModuleTabState::Loading => label.push_str(i18n::MODULES_TAB_LOADING_SUFFIX),
                ModuleTabState::Ready(_) => {}
            }
            let style = if is_active {
                button::primary
            } else {
                button::secondary
            };
            tab_row = tab_row.push(
                button(text(label).size(13))
                    .on_press(Message::SelectModuleTab(tab.module_id.clone()))
                    .style(style),
            );
        }
        layout = layout.push(tab_row);
        if let Some(tab) = active_tab {
            layout = layout.push(tab_content(tab, detail));
        }
    }

    container(layout)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
        .into()
}

fn tab_content<'a>(tab: &'a ModuleTab, detail: Option<&'a ItemDetail>) -> Element<'a, Message> {
    let header = row![
        text(tab.display_name.clone()).size(16),
        text(tab.module_id.clone()).size(11),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let filters = row![
        text_input(
            i18n::MODULES_QUERY_PLACEHOLDER,
            tab.query.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleQueryChanged)
        .width(Length::FillPortion(3)),
        text_input(
            i18n::MODULES_STATE_PLACEHOLDER,
            tab.state_filter.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleStateFilterChanged)
        .width(Length::FillPortion(2)),
        text_input(
            i18n::MODULES_LABEL_PLACEHOLDER,
            tab.label_filter.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleLabelFilterChanged)
        .width(Length::FillPortion(2)),
        button(text(i18n::MODULES_CLEAR_FILTERS))
            .on_press(Message::ClearModuleFilters)
            .style(button::secondary),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut body = column![header, filters].spacing(8);

    if let Some(empty_text) = tab.empty_text() {
        body = body.push(state_banner(&tab.state, empty_text));
    }

    if matches!(&tab.state, ModuleTabState::Ready(_)) && tab.empty_text().is_none() {
        if tab.has_truncated_marker() {
            body = body.push(
                container(text(i18n::MODULES_TRUNCATED_BANNER).size(11))
                    .padding([2, 8])
                    .style(container::rounded_box),
            );
        }
        let mut groups = column![].spacing(8).width(Length::Fill);
        for group in tab.groups() {
            let title = group
                .subtitle
                .clone()
                .filter(|subtitle| !subtitle.trim().is_empty())
                .unwrap_or_else(|| tab.display_name.clone());
            let mut group_column = column![text(title).size(14)].spacing(4).width(Length::Fill);
            for item in &group.items {
                group_column = group_column.push(item_row(tab.module_id.as_str(), item));
            }
            groups = groups.push(
                container(group_column)
                    .padding(6)
                    .width(Length::Fill)
                    .style(container::bordered_box),
            );
        }
        body = body.push(scrollable(groups).height(Length::Fill));
    }

    if let Some(detail) = detail {
        body = body.push(detail_panel(tab.module_id.as_str(), detail));
    }

    body.into()
}

fn state_banner<'a>(state: &ModuleTabState, empty_text: String) -> Element<'a, Message> {
    let (background, color) = match state {
        ModuleTabState::Error(_) => (Color::from_rgb8(0xdc, 0x26, 0x26), Color::WHITE),
        ModuleTabState::Disabled => (Color::from_rgb8(0x6b, 0x72, 0x80), Color::WHITE),
        _ => (Color::from_rgb8(0x33, 0x41, 0x55), Color::WHITE),
    };
    container(text(empty_text).size(12))
        .padding([4, 8])
        .width(Length::Fill)
        .style(move |_theme| {
            container::Style::default()
                .background(background)
                .color(color)
        })
        .into()
}

fn item_row<'a>(module_id: &str, row: &ItemRow) -> Element<'a, Message> {
    let mut header = row![text(row.title.clone()).size(14)]
        .spacing(6)
        .align_y(Alignment::Center);
    if let Some(state) = row
        .state
        .as_deref()
        .map(str::trim)
        .filter(|state| !state.is_empty())
    {
        header = header.push(
            container(text(state.to_owned()).size(10))
                .padding([1, 5])
                .style(container::rounded_box),
        );
    }
    if row.truncated_group {
        header = header.push(
            container(text(i18n::MODULES_TRUNCATED).size(10))
                .padding([1, 5])
                .style(|_theme| {
                    container::Style::default()
                        .background(Color::from_rgb8(0xb4, 0x53, 0x09))
                        .color(Color::WHITE)
                }),
        );
    }
    header = header.push(Space::new().width(Length::Fill));
    if let Some(url) = row.url.as_deref().filter(|url| !url.trim().is_empty()) {
        header = header.push(
            button(text(i18n::MODULES_OPEN_LINK).size(11))
                .on_press(Message::LinkClicked(url.to_owned()))
                .style(button::text),
        );
    }
    header = header.push(
        button(text(i18n::MODULES_DETAILS_BUTTON).size(11))
            .on_press(Message::OpenModuleItem {
                module: module_id.to_owned(),
                item: row.id.clone(),
            })
            .style(button::secondary),
    );
    header = header.push(
        button(text(i18n::MODULES_RUN_AGENT).size(11))
            .on_press(Message::RunModuleAgent {
                module: module_id.to_owned(),
                item: row.id.clone(),
            })
            .style(button::primary),
    );

    let mut meta = row![text(row.id.clone()).size(11)].spacing(8);
    if let Some(subtitle) = row
        .subtitle
        .as_deref()
        .map(str::trim)
        .filter(|subtitle| !subtitle.is_empty())
    {
        meta = meta.push(text(subtitle.to_owned()).size(11));
    }
    if !row.labels.is_empty() {
        meta = meta.push(text(row.labels.join(", ")).size(11));
    }

    let mut content = column![header, meta].spacing(4).width(Length::Fill);
    if !row.actions.is_empty() {
        let mut actions = row![].spacing(4).align_y(Alignment::Center);
        for action in &row.actions {
            actions = actions.push(
                button(text(action.label.clone()).size(11))
                    .on_press(Message::ModuleActionSelected {
                        module: module_id.to_owned(),
                        item: row.id.clone(),
                        action: action.id.clone(),
                    })
                    .style(button::secondary),
            );
        }
        content = content.push(actions);
    }

    container(content)
        .padding(6)
        .width(Length::Fill)
        .style(container::rounded_box)
        .into()
}

fn detail_panel<'a>(module_id: &str, detail: &ItemDetail) -> Element<'a, Message> {
    let mut content = column![
        text(i18n::MODULES_DETAIL_TITLE).size(14),
        text(detail.item.title.clone()).size(13),
        text(detail.item.id.clone()).size(11),
        text(detail.description.clone()).size(12),
    ]
    .spacing(4)
    .width(Length::Fill);
    if !detail.actions.is_empty() {
        let mut actions = row![].spacing(4).align_y(Alignment::Center);
        for action in &detail.actions {
            actions = actions.push(
                button(text(action.label.clone()).size(11))
                    .on_press(Message::ModuleActionSelected {
                        module: module_id.to_owned(),
                        item: detail.item.id.clone(),
                        action: action.id.clone(),
                    })
                    .style(button::secondary),
            );
        }
        content = content.push(actions);
    }
    container(content)
        .padding(8)
        .width(Length::Fill)
        .style(container::bordered_box)
        .into()
}
