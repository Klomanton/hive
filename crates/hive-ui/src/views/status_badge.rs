//! Status badge widget for session lists and tabs (spec §7).

use iced::widget::{container, text};
use iced::{Color, Element, Theme};

use crate::app::Message;
use crate::i18n;
use crate::sessions::StatusBadge;
use crate::style;

/// English label shown for a status badge.
pub fn label(badge: StatusBadge) -> &'static str {
    match badge {
        StatusBadge::Created => i18n::status_created(),
        StatusBadge::Queued => i18n::status_queued(),
        StatusBadge::Starting => i18n::status_starting(),
        StatusBadge::Idle => i18n::status_idle(),
        StatusBadge::Running => i18n::status_running(),
        StatusBadge::WaitingUser => i18n::status_waiting_user(),
        StatusBadge::Compacting => i18n::status_compacting(),
        StatusBadge::Done => i18n::status_done(),
        StatusBadge::Error => i18n::status_error(),
        StatusBadge::Stopped => i18n::status_stopped(),
        StatusBadge::Interrupted => i18n::status_interrupted(),
    }
}

/// Semantic status color for `badge` resolved from the active theme tokens.
pub fn color_for(theme: &Theme, badge: StatusBadge) -> Color {
    let t = style::tokens(theme);
    match badge {
        StatusBadge::Created | StatusBadge::Idle | StatusBadge::Stopped => t.disabled,
        StatusBadge::Queued | StatusBadge::Starting => t.info,
        StatusBadge::Running => t.warning,
        StatusBadge::WaitingUser => t.info,
        StatusBadge::Compacting => t.violet,
        StatusBadge::Done => t.success,
        StatusBadge::Error => t.danger,
        StatusBadge::Interrupted => t.primary,
    }
}

/// Status pill style using the theme-resolved semantic badge color.
pub fn pill(badge: StatusBadge) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| style::status_pill(color_for(theme, badge))(theme)
}

/// Circular status dot style using the theme-resolved semantic badge color.
pub fn dot(badge: StatusBadge) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| style::dot(color_for(theme, badge))(theme)
}

/// Renders a compact colored badge with its localized status label.
pub fn view<'a>(badge: StatusBadge) -> Element<'a, Message> {
    container(text(label(badge)).size(style::TEXT_MIN))
        .padding([2.0, 6.0])
        .style(pill(badge))
        .into()
}
