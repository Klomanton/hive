//! Universal source-module tab view (T73, spec §9.1–9.3, §12).
//!
//! Renders one [`ModuleTab`] or a row of module tabs with filters, grouped item rows, per-item
//! action buttons and the run-agent control. All data comes from the universal module
//! model: nothing here branches on a concrete module id.

use hive_mod_api::ItemDetail;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{font, Alignment, Color, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::modules::{ItemRow, ModuleTab, ModuleTabState};
use crate::style;
use crate::views::{empty, status};

/// Primary action of the modules empty state: refresh the module list.
pub fn empty_action() -> (&'static str, Message) {
    (i18n::modules_refresh(), Message::RefreshModules)
}

/// Action offered inside an empty or filtered module tab.
///
/// A module with no items at all offers a refresh; a tab whose filters hide every item
/// offers clearing the filters instead.
pub fn tab_empty_action(empty_items: bool) -> (&'static str, Message) {
    if empty_items {
        (i18n::modules_refresh(), Message::RefreshModules)
    } else {
        (i18n::modules_clear_filters(), Message::ClearModuleFilters)
    }
}

/// Browser link for a module item row, or `None` when the row has no non-empty URL.
pub fn open_link_url(row: &ItemRow) -> Option<&str> {
    row.url.as_deref().filter(|url| !url.trim().is_empty())
}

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
    let mut layout = column![page].spacing(style::SPACE_SM).height(Length::Fill);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }
    container(layout)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::panel)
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
    let mut layout = column![heading(i18n::modules_title())]
        .spacing(style::SPACE_SM)
        .height(Length::Fill);
    if let Some(status_line) = status_line {
        layout = layout.push(status::view(status_line, details, details_open));
    }

    if tabs.is_empty() {
        let (label, message) = empty_action();
        layout = layout.push(empty::view(
            i18n::empty_modules_title(),
            i18n::modules_empty(),
            Some((label, message)),
            None,
            &[],
        ));
    } else {
        let active_tab = active
            .and_then(|active| tabs.iter().find(|tab| tab.module_id == active))
            .or_else(|| tabs.first());
        let mut tab_row = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
        for tab in tabs {
            let is_active = active_tab
                .map(|current| current.module_id == tab.module_id)
                .unwrap_or(false);
            let mut label = tab.display_name.clone();
            match &tab.state {
                ModuleTabState::Error(_) => label.push_str(i18n::modules_tab_error_suffix()),
                ModuleTabState::Disabled => label.push_str(i18n::modules_tab_disabled_suffix()),
                ModuleTabState::Loading => label.push_str(i18n::modules_tab_loading_suffix()),
                ModuleTabState::Ready(_) => {}
            }
            tab_row = tab_row.push(
                button(text(label).size(style::TEXT_SECONDARY))
                    .on_press(Message::SelectModuleTab(tab.module_id.clone()))
                    .padding([4.0, 8.0])
                    .style(style::tab_button(is_active)),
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
        .padding(style::SPACE_MD)
        .style(style::panel)
        .into()
}

fn tab_content<'a>(tab: &'a ModuleTab, detail: Option<&'a ItemDetail>) -> Element<'a, Message> {
    let header = row![
        text(tab.display_name.clone())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        text(tab.module_id.clone())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let filters = row![
        text_input(
            i18n::modules_query_placeholder(),
            tab.query.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleQueryChanged)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::FillPortion(3)),
        text_input(
            i18n::modules_state_placeholder(),
            tab.state_filter.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleStateFilterChanged)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::FillPortion(2)),
        text_input(
            i18n::modules_label_placeholder(),
            tab.label_filter.as_deref().unwrap_or(""),
        )
        .on_input(Message::ModuleLabelFilterChanged)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::FillPortion(2)),
        button(text(i18n::modules_clear_filters()).size(style::TEXT_BODY))
            .on_press(Message::ClearModuleFilters)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let mut body = column![header, filters]
        .spacing(style::SPACE_SM)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(empty_text) = tab.empty_text() {
        match &tab.state {
            ModuleTabState::Disabled => {
                let (label, message) = empty_action();
                body = body.push(empty::view(
                    tab.display_name.as_str(),
                    i18n::modules_disabled(),
                    Some((label, message)),
                    None,
                    &[],
                ));
            }
            ModuleTabState::Ready(items) => {
                let empty_items = items.is_empty();
                let message = if empty_items {
                    i18n::modules_no_items()
                } else {
                    i18n::modules_no_match()
                };
                let (label, action) = tab_empty_action(empty_items);
                body = body.push(empty::view(
                    tab.display_name.as_str(),
                    message,
                    Some((label, action)),
                    None,
                    &[],
                ));
            }
            ModuleTabState::Loading | ModuleTabState::Error(_) => {
                body = body.push(state_banner(&tab.state, empty_text));
            }
        }
    }

    if matches!(&tab.state, ModuleTabState::Ready(_)) && tab.empty_text().is_none() {
        if tab.has_truncated_marker() {
            body = body.push(
                container(text(i18n::modules_truncated_banner()).size(style::TEXT_CAPTION))
                    .padding([2.0, 8.0])
                    .style(style::pill(style::WARNING)),
            );
        }
        let mut groups = column![].spacing(style::SPACE_SM).width(Length::Fill);
        for group in tab.groups() {
            let title = group
                .subtitle
                .clone()
                .filter(|subtitle| !subtitle.trim().is_empty())
                .unwrap_or_else(|| tab.display_name.clone());
            let mut group_column = column![text(title)
                .size(style::TEXT_CAPTION)
                .style(style::text_muted)]
            .spacing(style::SPACE_XS)
            .width(Length::Fill);
            for item in &group.items {
                group_column = group_column.push(item_row(tab.module_id.as_str(), item));
            }
            groups = groups.push(
                container(group_column)
                    .padding(style::SPACE_SM)
                    .width(Length::Fill)
                    .style(style::card),
            );
        }
        body = body.push(
            scrollable(groups)
                .style(style::scrollable)
                .height(Length::Fill),
        );
    }

    if let Some(detail) = detail {
        body = body.push(detail_panel(tab.module_id.as_str(), detail));
    }

    body.into()
}

fn state_banner<'a>(state: &ModuleTabState, empty_text: String) -> Element<'a, Message> {
    let banner = text(empty_text).size(style::TEXT_SECONDARY);
    let banner = match state {
        ModuleTabState::Error(_) => banner.style(style::text_danger),
        _ => banner.style(style::text_info),
    };
    container(banner)
        .padding([style::SPACE_SM, style::SPACE_MD])
        .width(Length::Fill)
        .style(style::card)
        .into()
}

fn item_row<'a>(module_id: &str, row: &ItemRow) -> Element<'a, Message> {
    let mut header = row![text(row.title.clone())
        .size(style::TEXT_SECONDARY)
        .style(style::text_primary)]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    if let Some(state) = row
        .state
        .as_deref()
        .map(str::trim)
        .filter(|state| !state.is_empty())
    {
        header = header.push(pill(state, style::INFO));
    }
    if row.truncated_group {
        header = header.push(pill(i18n::modules_truncated(), style::WARNING));
    }
    header = header.push(Space::new().width(Length::Fill));
    if let Some(url) = open_link_url(row) {
        header = header.push(
            button(text(i18n::modules_open_link()).size(style::TEXT_SECONDARY))
                .on_press(Message::LinkClicked(url.to_owned()))
                .padding([4.0, 8.0])
                .style(style::ghost_button),
        );
    }
    header = header.push(
        button(text(i18n::modules_details_button()).size(style::TEXT_BODY))
            .on_press(Message::OpenModuleItem {
                module: module_id.to_owned(),
                item: row.id.clone(),
            })
            .padding([4.0, 8.0])
            .style(style::secondary_button),
    );
    header = header.push(
        button(text(i18n::modules_run_agent()).size(style::TEXT_BODY))
            .on_press(Message::RunModuleAgent {
                module: module_id.to_owned(),
                item: row.id.clone(),
            })
            .padding([4.0, 8.0])
            .style(style::ghost_button),
    );

    let mut meta = row![text(row.id.clone())
        .size(style::TEXT_CAPTION)
        .style(style::text_muted)]
    .spacing(style::SPACE_SM);
    if let Some(subtitle) = row
        .subtitle
        .as_deref()
        .map(str::trim)
        .filter(|subtitle| !subtitle.is_empty())
    {
        meta = meta.push(
            text(subtitle.to_owned())
                .size(style::TEXT_CAPTION)
                .style(style::text_muted),
        );
    }
    if !row.labels.is_empty() {
        meta = meta.push(
            text(row.labels.join(", "))
                .size(style::TEXT_CAPTION)
                .style(style::text_muted),
        );
    }

    let mut content = column![header, meta]
        .spacing(style::SPACE_XS)
        .width(Length::Fill);
    if !row.actions.is_empty() {
        let mut actions = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
        for action in &row.actions {
            actions = actions.push(
                button(text(action.label.clone()).size(style::TEXT_BODY))
                    .on_press(Message::ModuleActionSelected {
                        module: module_id.to_owned(),
                        item: row.id.clone(),
                        action: action.id.clone(),
                    })
                    .padding([4.0, 8.0])
                    .style(style::secondary_button),
            );
        }
        content = content.push(actions);
    }

    container(content)
        .padding([style::SPACE_SM, style::SPACE_MD])
        .width(Length::Fill)
        .style(style::card)
        .into()
}

fn detail_panel<'a>(module_id: &str, detail: &ItemDetail) -> Element<'a, Message> {
    let mut content = column![
        subheading(i18n::modules_detail_title()),
        text(detail.item.title.clone())
            .size(style::TEXT_SECONDARY)
            .style(style::text_primary),
        text(detail.item.id.clone())
            .size(style::TEXT_CAPTION)
            .style(style::text_muted),
        text(detail.description.clone())
            .size(style::TEXT_BODY)
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_SM)
    .width(Length::Fill);
    if !detail.actions.is_empty() {
        let mut actions = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
        for action in &detail.actions {
            actions = actions.push(
                button(text(action.label.clone()).size(style::TEXT_BODY))
                    .on_press(Message::ModuleActionSelected {
                        module: module_id.to_owned(),
                        item: detail.item.id.clone(),
                        action: action.id.clone(),
                    })
                    .padding([4.0, 8.0])
                    .style(style::secondary_button),
            );
        }
        content = content.push(actions);
    }
    container(content)
        .padding(style::SPACE_MD)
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

/// Translucent status pill: colored text over a 16% alpha tint of the same color.
fn pill<'a>(label: impl Into<String>, color: Color) -> Element<'a, Message> {
    container(text(label.into()).size(style::TEXT_MIN))
        .padding([1.0, 5.0])
        .style(style::pill(color))
        .into()
}
