//! Session tab strip with status badges, close buttons and status counters.

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::sessions::{SessionTabs, StatusCounts};
use crate::style;
use crate::views::status_badge;

/// Maximum number of title characters shown on a compact tab.
pub const TAB_TITLE_MAX: usize = 24;

/// Truncates a tab title to `max_chars` characters plus an ellipsis when it is longer.
pub fn truncate_title(title: &str, max_chars: usize) -> String {
    let count = title.chars().count();
    if count <= max_chars {
        return title.to_owned();
    }
    let mut truncated: String = title.chars().take(max_chars).collect();
    truncated.push('…');
    truncated
}

/// Renders the full-width tab strip: a single horizontally scrollable row of compact tabs on the
/// left and the aggregated counters right-aligned on the same header row.
pub fn view<'a>(tabs: &'a SessionTabs) -> Element<'a, Message> {
    let active = tabs.active();
    let mut strip = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);

    if tabs.tabs().is_empty() {
        strip = strip.push(
            text(i18n::session_placeholder())
                .size(style::TEXT_SECONDARY)
                .style(style::text_muted),
        );
    } else {
        for tab in tabs.tabs() {
            let is_active = active == Some(tab.id.as_str());
            let title = truncate_title(&tab.title, TAB_TITLE_MAX);
            let select = button(
                text(title)
                    .size(style::TEXT_SECONDARY)
                    .font(tab_font(is_active))
                    .style(if is_active {
                        style::text_primary
                    } else {
                        style::text_secondary
                    }),
            )
            .padding([4.0, 8.0])
            .on_press(Message::ActivateTab(tab.id.clone()))
            .style(style::tab_button(is_active));
            let close = button(
                text(i18n::close_tab_button())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .padding([2.0, 4.0])
            .on_press(Message::RequestCloseTab(tab.id.clone()))
            .style(style::ghost_button);
            let item = row![select, status_badge::view(tab.badge), close]
                .spacing(style::SPACE_XS)
                .align_y(Alignment::Center);
            strip = strip.push(item);
        }
    }

    let scroller = scrollable(strip)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(2.0).scroller_width(2.0),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(28.0))
        .style(style::scrollable);

    let header = row![scroller, counts_view(tabs.counts())]
        .spacing(style::SPACE_SM)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let divider = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::divider);

    column![
        container(header)
            .width(Length::Fill)
            .padding([4.0, style::SPACE_SM])
            .style(|_theme| container::Style {
                text_color: None,
                background: None,
                border: iced::Border::default(),
                shadow: iced::Shadow::default(),
                snap: true,
            }),
        divider,
    ]
    .width(Length::Fill)
    .spacing(0)
    .into()
}

/// Renders the aggregated status counters matching the `status.json` counts block.
pub fn counts_view<'a>(counts: StatusCounts) -> Element<'a, Message> {
    let counter = |label: &'static str, value: usize| {
        text(format!("{label}: {value}"))
            .size(style::TEXT_MIN)
            .style(style::text_muted)
    };
    row![
        counter(i18n::counts_running(), counts.running),
        counter(i18n::counts_waiting(), counts.waiting),
        counter(i18n::counts_error(), counts.error),
        counter(i18n::counts_queued(), counts.queued),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .into()
}

fn tab_font(active: bool) -> Font {
    if active {
        Font {
            weight: font::Weight::Semibold,
            ..Font::DEFAULT
        }
    } else {
        Font::DEFAULT
    }
}
