//! Command palette overlay for Ctrl+K: filter input, keyboard-selected list of commands,
//! projects and open sessions (wave U2b).

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{alignment, font, Alignment, Element, Font, Length, Padding};

use crate::app::Message;
use crate::command_palette::{Command, CommandPalette, Entry, PaletteItem};
use crate::i18n;
use crate::icons;
use crate::style;

/// Stable widget id of the command palette input, used to autofocus it when opened.
pub const INPUT_ID: &str = "hive-command-palette";
/// Stable widget id of the palette panel container.
pub const PANEL_ID: &str = "hive-command-palette-panel";
/// Prefix of the widget ids assigned to row hint chips (used by layout tests).
pub const HINT_CHIP_ID_PREFIX: &str = "hive-command-palette-hint-";

/// Height of one palette row in the scrollable list.
pub const ROW_HEIGHT: f32 = 34.0;
/// Maximum number of whole rows visible in the scrollable list before it scrolls.
pub const MAX_VISIBLE_ROWS: usize = 8;
/// Vertical padding above and below the rows inside the scrollable list.
pub const LIST_PADDING: f32 = 4.0;
/// Width of the thin overlay scrollbar on the right edge of the list.
pub const SCROLLBAR_WIDTH: f32 = 6.0;
/// Right gutter reserved inside the scrollable content so rows never run under the scrollbar
/// (the scrollbar itself plus a `SPACE_SM` breathing gap).
pub const LIST_GUTTER: f32 = 14.0;
/// Outer scrim padding on the left/right (and the maximum top/bottom padding).
pub const SCRIM_PADDING: f32 = 48.0;
/// Default viewport height used by [`view`] when the caller does not pass the real window size.
pub const DEFAULT_VIEWPORT_HEIGHT: f32 = 800.0;
/// Height of the header row (title + Esc chip), measured from a headless layout pass.
pub const HEADER_HEIGHT: f32 = 19.5;
/// Height of the filter text input (text line plus vertical padding), measured headlessly.
pub const INPUT_HEIGHT: f32 = 32.2;
/// Slack subtracted from the viewport so rounding/font metric drift never clips the panel.
pub const LAYOUT_MARGIN: f32 = 4.0;
/// Panel chrome around the scrollable list: panel padding, header, input and column spacing.
pub const PANEL_CHROME_HEIGHT: f32 =
    2.0 * style::SPACE_MD + HEADER_HEIGHT + INPUT_HEIGHT + 2.0 * style::SPACE_SM;
/// Height of the empty-state card (one text line plus card padding).
const EMPTY_CARD_HEIGHT: f32 = 48.0;

/// Widget id of the command palette input so the app can focus it when the overlay opens.
pub fn input_id() -> iced::widget::Id {
    iced::widget::Id::new(INPUT_ID)
}

/// Widget id of the hint chip on the row at `index` within the filtered list.
pub fn hint_chip_id(index: usize) -> iced::widget::Id {
    iced::widget::Id::from(format!("{HINT_CHIP_ID_PREFIX}{index}"))
}

/// Height of `visible` whole rows plus top/bottom list padding.
fn list_height_for_rows(visible: f32) -> f32 {
    visible * ROW_HEIGHT + (visible - 1.0) * style::SPACE_XS + 2.0 * LIST_PADDING
}

/// Height of the scrollable list for `row_count` rows, snapped to whole rows.
///
/// The list always shows between one and [`MAX_VISIBLE_ROWS`] whole rows plus
/// [`LIST_PADDING`] on both top and bottom, so the last visible row is never cut in half.
pub fn list_height_for(row_count: usize) -> f32 {
    list_height_for_rows(row_count.clamp(1, MAX_VISIBLE_ROWS) as f32)
}

/// Vertical scrim padding: the full [`SCRIM_PADDING`] when it fits, otherwise shrunk so the
/// panel (chrome plus at least `min_list_height`) still fits inside `viewport_height`.
fn vertical_scrim_padding(viewport_height: f32, min_list_height: f32) -> f32 {
    let extra = viewport_height - PANEL_CHROME_HEIGHT - LAYOUT_MARGIN - min_list_height;
    (extra / 2.0).clamp(0.0, SCRIM_PADDING)
}

/// Space left for the scrollable list inside `viewport_height` for a given scrim padding.
fn available_list_height(viewport_height: f32, scrim_padding: f32) -> f32 {
    (viewport_height - 2.0 * scrim_padding - PANEL_CHROME_HEIGHT - LAYOUT_MARGIN).max(0.0)
}

/// Maximum number of whole rows that fit in `available_list_height`.
fn fitting_rows(available_list_height: f32) -> f32 {
    ((available_list_height - 2.0 * LIST_PADDING + style::SPACE_XS)
        / (ROW_HEIGHT + style::SPACE_XS))
        .floor()
        .max(1.0)
}

/// Height of the scrollable list for `item_count` rows when the window is `viewport_height` tall.
///
/// Derives the available list height from the real viewport minus the measured vertical chrome
/// (scrim padding, panel padding, header, input and spacing plus [`LAYOUT_MARGIN`]) and snaps to
/// whole rows, so a short window never cuts the last visible row in half.
pub fn list_height_for_viewport(item_count: usize, viewport_height: f32) -> f32 {
    let scrim_padding = vertical_scrim_padding(viewport_height, list_height_for(0));
    let available = available_list_height(viewport_height, scrim_padding);
    let max_rows = item_count.clamp(1, MAX_VISIBLE_ROWS) as f32;
    let visible = fitting_rows(available).min(max_rows).max(1.0);
    list_height_for_rows(visible)
}

/// Height of the scrollable list when there are no matches: tall enough for the empty card.
pub fn empty_list_height() -> f32 {
    list_height_for(0).max(EMPTY_CARD_HEIGHT + 2.0 * LIST_PADDING)
}

/// Empty-state list height fitted to the viewport (keeps the card height whenever it fits).
pub fn empty_list_height_for_viewport(viewport_height: f32) -> f32 {
    let base = empty_list_height();
    let scrim_padding = vertical_scrim_padding(viewport_height, base);
    let available = available_list_height(viewport_height, scrim_padding);
    base.min(available)
}

/// Renders the command palette overlay with input and filtered row list.
pub fn view<'a>(palette: &'a CommandPalette) -> Element<'a, Message> {
    view_with_viewport(palette, DEFAULT_VIEWPORT_HEIGHT)
}

/// Renders the command palette overlay for a window that is `viewport_height` tall.
pub fn view_with_viewport<'a>(
    palette: &'a CommandPalette,
    viewport_height: f32,
) -> Element<'a, Message> {
    let header = row![
        text(i18n::command_palette_title())
            .size(style::TEXT_HEADING)
            .font(semibold())
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        container(
            text("Esc")
                .size(style::TEXT_MIN)
                .font(style::FONT_MONO)
                .style(style::text_secondary),
        )
        .padding([1.0, 5.0])
        .style(style::status_chip),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let input = text_input(i18n::command_palette_placeholder(), palette.query())
        .id(input_id())
        .on_input(Message::CommandPaletteQueryChanged)
        .on_submit(Message::CommandPaletteSubmit)
        .padding([7.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::Fill);

    let filtered = palette.filtered();
    let selected_index = palette.selected_index();
    let mut list = column![].spacing(style::SPACE_XS).width(Length::Fill);
    if filtered.is_empty() {
        list = list.push(
            container(
                text(i18n::command_palette_no_matches())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .padding(style::SPACE_MD)
            .width(Length::Fill)
            .style(style::card),
        );
    } else {
        for (index, entry) in filtered.iter().enumerate() {
            list = list.push(palette_row(entry, index, index == selected_index));
        }
    }

    let (list_height, scrim_padding) = if filtered.is_empty() {
        (
            empty_list_height_for_viewport(viewport_height),
            vertical_scrim_padding(viewport_height, empty_list_height()),
        )
    } else {
        (
            list_height_for_viewport(filtered.len(), viewport_height),
            vertical_scrim_padding(viewport_height, list_height_for(0)),
        )
    };

    // Vertical padding around the rows plus a right gutter that keeps row content (and the
    // hint chips in particular) clear of the overlay scrollbar drawn on the list edge.
    let list_content = container(list)
        .padding(Padding {
            top: LIST_PADDING,
            right: LIST_GUTTER,
            bottom: LIST_PADDING,
            left: 0.0,
        })
        .width(Length::Fill);

    let panel = container(
        column![
            header,
            input,
            scrollable(list_content)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(SCROLLBAR_WIDTH)
                        .scroller_width(SCROLLBAR_WIDTH),
                ))
                .style(style::scrollable)
                .height(Length::Fixed(list_height)),
        ]
        .spacing(style::SPACE_SM)
        .width(Length::Fill),
    )
    .padding(style::SPACE_MD)
    .max_width(560.0)
    .id(PANEL_ID)
    .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: scrim_padding,
            right: SCRIM_PADDING,
            bottom: scrim_padding,
            left: SCRIM_PADDING,
        })
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}

fn palette_row<'a>(entry: &Entry, index: usize, is_selected: bool) -> Element<'a, Message> {
    let label_style = if is_selected {
        style::text_primary
    } else {
        style::text_secondary
    };
    let icon_style = if is_selected {
        style::text_primary
    } else {
        style::text_muted
    };

    let mut content = row![container(
        Space::new()
            .width(Length::Fixed(3.0))
            .height(Length::Fixed(ROW_HEIGHT - 2.0)),
    )
    .style(style::accent_bar(is_selected))]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(icon) = item_icon(&entry.item) {
        content = content.push(icon.size(16.0).style(icon_style));
    }

    // The label takes the remaining width and clips its single-line text, so a long label
    // can never squeeze the fixed-size hint chip on the right out of the row.
    content = content.push(
        container(
            text(entry.label.clone())
                .size(style::TEXT_SECONDARY)
                .style(label_style)
                .wrapping(Wrapping::None)
                .align_x(alignment::Horizontal::Left),
        )
        .width(Length::Fill)
        .clip(true),
    );

    if let Some(hint) = entry.hint.as_deref().map(str::to_owned) {
        content = content.push(
            container(
                text(hint)
                    .size(style::TEXT_MIN)
                    .font(style::FONT_MONO)
                    .style(style::text_secondary)
                    .wrapping(Wrapping::None),
            )
            .id(hint_chip_id(index))
            .padding([1.0, 5.0])
            .style(style::status_chip),
        );
    }

    button(content)
        .width(Length::Fill)
        .height(Length::Fixed(ROW_HEIGHT))
        .padding(0)
        .on_press(Message::CommandPaletteItemSelected(index))
        .style(style::sidebar_item(is_selected))
        .into()
}

fn item_icon(item: &PaletteItem) -> Option<icons::Icon> {
    let icon = match item {
        PaletteItem::Command(Command::NewSession) => icons::plus(),
        PaletteItem::Command(Command::OpenHistory) => icons::history(),
        PaletteItem::Command(Command::OpenSubs) => icons::wallet(),
        PaletteItem::Command(Command::OpenModules) => icons::database(),
        PaletteItem::Command(Command::OpenTerminal) => icons::terminal(),
        PaletteItem::Command(Command::OpenSettings) => icons::settings(),
        PaletteItem::Command(Command::ToggleTheme) => icons::moon(),
        PaletteItem::Command(Command::ShowShortcuts) => icons::keyboard(),
        PaletteItem::Command(Command::OpenProjectPalette) => icons::command(),
        PaletteItem::Project(_) => icons::folder(),
        PaletteItem::Session(_) => icons::terminal(),
    };
    Some(icon)
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}
