//! Subscriptions page: active/fallback subscription, last check time, readiness badges and
//! the UC-10 red active badge indicator (spec §10, T14).

use iced::widget::{column, container, row, text};
use iced::{font, Alignment, Color, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::style;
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
    let mut header = row![heading(i18n::subs_title())].spacing(style::SPACE_SM);
    if refreshing {
        header = header.push(
            text(i18n::subs_refreshing())
                .size(style::TEXT_CAPTION)
                .style(style::text_muted),
        );
    }

    let active_label = subs
        .active_label()
        .unwrap_or_else(|| i18n::subs_unknown().to_owned());
    let mut active_row = row![
        label(format!("{}:", i18n::subs_active())),
        subscription_badge(
            active_label,
            subs.state == SubsState::Loaded && !subs.active_badge_red
        ),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    if subs.active_badge_red {
        active_row = active_row.push(pill(i18n::subs_active_warning(), style::DANGER));
    }

    let fallback_label = subs
        .fallback_label()
        .unwrap_or_else(|| i18n::subs_unknown().to_owned());
    let fallback_row = row![
        label(format!("{}:", i18n::subs_fallback())),
        text(fallback_label)
            .size(style::TEXT_BODY)
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let checked_at = if subs.checked_at > 0 {
        subs.checked_at.to_string()
    } else {
        i18n::subs_unknown().to_owned()
    };
    let checked_row = row![
        label(format!("{}:", i18n::subs_checked_at())),
        text(checked_at)
            .size(style::TEXT_BODY)
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let mut providers = column![subheading(i18n::subs_readiness())].spacing(style::SPACE_SM);
    if subs.badges.is_empty() {
        providers = providers.push(
            text(i18n::subs_no_providers())
                .size(style::TEXT_SECONDARY)
                .style(style::text_muted),
        );
    } else {
        for badge in &subs.badges {
            providers = providers.push(provider_badge_row(badge));
        }
    }

    let mut page = column![header, active_row, fallback_row, checked_row].spacing(style::SPACE_MD);
    if let Some(status_line) = status_line {
        page = page.push(status::view(status_line, details, details_open));
    }
    page = page.push(providers);

    container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(style::SPACE_MD)
        .style(style::panel)
        .into()
}

fn subscription_badge<'a>(label: String, ok: bool) -> Element<'a, Message> {
    let color = if ok { style::SUCCESS } else { style::DANGER };
    pill(label, color)
}

fn readiness_color(badge: &ReadinessBadge) -> Color {
    match badge.readiness {
        hive_core::subs::Readiness::Ready => style::SUCCESS,
        hive_core::subs::Readiness::NotReady | hive_core::subs::Readiness::Invalid => style::DANGER,
        hive_core::subs::Readiness::Unknown => style::DISABLED,
    }
}

fn provider_badge_row<'a>(badge: &'a ReadinessBadge) -> Element<'a, Message> {
    let mut row = row![
        text(badge.provider.as_str())
            .size(style::TEXT_SECONDARY)
            .style(style::text_primary),
        pill(badge.label.as_str(), readiness_color(badge)),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);
    if let Some(reason) = badge
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        row = row.push(
            text(reason)
                .size(style::TEXT_CAPTION)
                .style(style::text_muted),
        );
    }
    row.into()
}

/// Muted 12px field label.
fn label(text_value: impl Into<String>) -> Element<'static, Message> {
    text(text_value.into())
        .size(style::TEXT_CAPTION)
        .style(style::text_muted)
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
