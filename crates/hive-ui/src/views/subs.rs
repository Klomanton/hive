//! Subscriptions page: active/fallback subscription, last check time, readiness badges and
//! the UC-10 red active badge indicator (spec §10, T14).

use iced::widget::{column, container, row, text};
use iced::{Alignment, Color, Element, Length};

use crate::app::Message;
use crate::i18n;
use crate::subs::{ReadinessBadge, SubsState, SubsView};
use crate::views::status;

/// Renders the subscriptions page.
pub fn view<'a>(subs: &'a SubsView) -> Element<'a, Message> {
    view_with_status(subs, None, None, false)
}

/// Renders the subscriptions page with an optional status line and error details.
pub fn view_with_status<'a>(
    subs: &'a SubsView,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
) -> Element<'a, Message> {
    view_with_status_and_refresh(subs, status_line, details, details_open, false)
}

/// Renders the subscriptions page including the background refresh indicator.
pub fn view_with_status_and_refresh<'a>(
    subs: &'a SubsView,
    status_line: Option<&'a str>,
    details: Option<&'a str>,
    details_open: bool,
    refreshing: bool,
) -> Element<'a, Message> {
    let mut header = row![text(i18n::SUBS_TITLE).size(18)].spacing(8);
    if refreshing {
        header = header.push(text(i18n::SUBS_REFRESHING).size(12));
    }

    let active_label = subs
        .active_label()
        .unwrap_or_else(|| i18n::SUBS_UNKNOWN.to_owned());
    let mut active_row = row![
        text(format!("{}:", i18n::SUBS_ACTIVE)).size(13),
        subscription_badge(
            active_label,
            subs.state == SubsState::Loaded && !subs.active_badge_red
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if subs.active_badge_red {
        active_row = active_row.push(
            container(text(i18n::SUBS_ACTIVE_WARNING).size(11))
                .padding([1, 6])
                .style(|_theme| {
                    container::Style::default()
                        .background(Color::from_rgb8(0xdc, 0x26, 0x26))
                        .color(Color::WHITE)
                }),
        );
    }

    let fallback_label = subs
        .fallback_label()
        .unwrap_or_else(|| i18n::SUBS_UNKNOWN.to_owned());
    let fallback_row = row![
        text(format!("{}:", i18n::SUBS_FALLBACK)).size(13),
        text(fallback_label).size(13),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let checked_at = if subs.checked_at > 0 {
        subs.checked_at.to_string()
    } else {
        i18n::SUBS_UNKNOWN.to_owned()
    };
    let checked_row = row![
        text(format!("{}:", i18n::SUBS_CHECKED_AT)).size(13),
        text(checked_at).size(13),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut providers = column![text(i18n::SUBS_READINESS).size(14)].spacing(6);
    if subs.badges.is_empty() {
        providers = providers.push(text(i18n::SUBS_NO_PROVIDERS).size(12));
    } else {
        for badge in &subs.badges {
            providers = providers.push(provider_badge_row(badge));
        }
    }

    let mut page = column![header, active_row, fallback_row, checked_row].spacing(10);
    if let Some(status_line) = status_line {
        page = page.push(status::view(status_line, details, details_open));
    }
    page = page.push(providers);

    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(container::bordered_box)
        .into()
}

fn subscription_badge<'a>(label: String, ok: bool) -> Element<'a, Message> {
    container(text(label).size(13))
        .padding([2, 8])
        .style(move |_theme| {
            let background = if ok {
                Color::from_rgb8(0x16, 0xa3, 0x4a)
            } else {
                Color::from_rgb8(0xdc, 0x26, 0x26)
            };
            container::Style::default()
                .background(background)
                .color(Color::WHITE)
        })
        .into()
}

fn readiness_color(badge: &ReadinessBadge) -> Color {
    match badge.readiness {
        hive_core::subs::Readiness::Ready => Color::from_rgb8(0x16, 0xa3, 0x4a),
        hive_core::subs::Readiness::NotReady | hive_core::subs::Readiness::Invalid => {
            Color::from_rgb8(0xdc, 0x26, 0x26)
        }
        hive_core::subs::Readiness::Unknown => Color::from_rgb8(0x6b, 0x72, 0x80),
    }
}

fn provider_badge_row<'a>(badge: &'a ReadinessBadge) -> Element<'a, Message> {
    let colored = container(text(badge.label.as_str()).size(11))
        .padding([1, 6])
        .style(move |_theme| {
            container::Style::default()
                .background(readiness_color(badge))
                .color(Color::WHITE)
        });
    let mut row = row![text(badge.provider.as_str()).size(13), colored]
        .spacing(8)
        .align_y(Alignment::Center);
    if let Some(reason) = badge
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        row = row.push(text(reason).size(11));
    }
    row.into()
}
