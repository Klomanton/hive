//! Status badge widget for session lists and tabs (spec §7).

use iced::widget::{container, text};
use iced::{Color, Element};

use crate::app::Message;
use crate::i18n;
use crate::sessions::StatusBadge;

/// English label shown for a status badge.
pub fn label(badge: StatusBadge) -> &'static str {
    match badge {
        StatusBadge::Created => i18n::STATUS_CREATED,
        StatusBadge::Queued => i18n::STATUS_QUEUED,
        StatusBadge::Starting => i18n::STATUS_STARTING,
        StatusBadge::Idle => i18n::STATUS_IDLE,
        StatusBadge::Running => i18n::STATUS_RUNNING,
        StatusBadge::WaitingUser => i18n::STATUS_WAITING_USER,
        StatusBadge::Compacting => i18n::STATUS_COMPACTING,
        StatusBadge::Done => i18n::STATUS_DONE,
        StatusBadge::Error => i18n::STATUS_ERROR,
        StatusBadge::Stopped => i18n::STATUS_STOPPED,
        StatusBadge::Interrupted => i18n::STATUS_INTERRUPTED,
    }
}

/// Background color associated with a status badge.
pub fn color(badge: StatusBadge) -> Color {
    match badge {
        StatusBadge::Created => Color::from_rgb8(0x6b, 0x72, 0x80),
        StatusBadge::Queued => Color::from_rgb8(0x25, 0x63, 0xeb),
        StatusBadge::Starting => Color::from_rgb8(0x08, 0x91, 0xb2),
        StatusBadge::Idle => Color::from_rgb8(0x47, 0x55, 0x69),
        StatusBadge::Running => Color::from_rgb8(0x16, 0xa3, 0x4a),
        StatusBadge::WaitingUser => Color::from_rgb8(0xd9, 0x77, 0x06),
        StatusBadge::Compacting => Color::from_rgb8(0x7c, 0x3a, 0xed),
        StatusBadge::Done => Color::from_rgb8(0x0d, 0x94, 0x88),
        StatusBadge::Error => Color::from_rgb8(0xdc, 0x26, 0x26),
        StatusBadge::Stopped => Color::from_rgb8(0x57, 0x5f, 0x6b),
        StatusBadge::Interrupted => Color::from_rgb8(0xea, 0x58, 0x0c),
    }
}

/// Renders a compact colored badge with its English status label.
pub fn view<'a>(badge: StatusBadge) -> Element<'a, Message> {
    container(text(label(badge)).size(11))
        .padding([1, 6])
        .style(move |_theme| {
            container::Style::default()
                .background(color(badge))
                .color(Color::WHITE)
        })
        .into()
}
