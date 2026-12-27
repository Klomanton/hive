//! Searchable select overlay and closed control (spec §12).

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{alignment, font, Alignment, Element, Font, Length};

use crate::app::Message;
use crate::i18n;
use crate::select::SearchSelect;
use crate::style;

/// Stable widget id of the select overlay's search input, used to autofocus it when opened.
pub const SEARCH_INPUT_ID: &str = "hive-search-select";

/// Height of one option row in the scrollable list.
const LIST_ROW_HEIGHT: f32 = 34.0;
/// Extra padding around the rows in the scrollable list.
const LIST_PADDING: f32 = 10.0;
/// Maximum number of option rows shown before the list starts scrolling.
const MAX_VISIBLE_ROWS: usize = 10;

/// Widget id of the search input so the app can focus it when the overlay opens.
pub fn search_input_id() -> iced::widget::Id {
    iced::widget::Id::new(SEARCH_INPUT_ID)
}

/// Renders the searchable select overlay: header, search input and filtered option list.
pub fn view<'a>(select: &'a SearchSelect) -> Element<'a, Message> {
    let header = row![
        text(select.title())
            .size(style::TEXT_HEADING)
            .font(Font {
                weight: font::Weight::Semibold,
                ..Font::DEFAULT
            })
            .style(style::text_primary),
        Space::new().width(Length::Fill),
        button(text(i18n::cancel()).size(style::TEXT_BODY))
            .on_press(Message::CloseSelect)
            .padding([6.0, 10.0])
            .style(style::ghost_button),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    let input = text_input(select.placeholder(), select.query())
        .id(search_input_id())
        .on_input(Message::SelectQueryChanged)
        .on_submit(Message::SelectFirstMatch)
        .padding([6.0, 10.0])
        .size(style::TEXT_BODY)
        .style(style::input)
        .width(Length::Fill);

    let filtered = select.filtered();
    let visible_rows = filtered.len().clamp(1, MAX_VISIBLE_ROWS) as f32;
    let list_height = visible_rows * LIST_ROW_HEIGHT + LIST_PADDING;
    let mut list = column![].spacing(style::SPACE_XS).width(Length::Fill);
    if filtered.is_empty() {
        list = list.push(
            container(
                text(select.empty_text())
                    .size(style::TEXT_SECONDARY)
                    .style(style::text_muted),
            )
            .padding(style::SPACE_MD)
            .width(Length::Fill)
            .style(style::card),
        );
    } else {
        for option in filtered {
            let is_selected = select.selected() == Some(option.value.as_str());
            let item = button(
                container(
                    text(option.label.clone())
                        .size(style::TEXT_SECONDARY)
                        .style(if is_selected {
                            style::text_primary
                        } else {
                            style::text_secondary
                        }),
                )
                .width(Length::Fill)
                .align_x(alignment::Horizontal::Left),
            )
            .width(Length::Fill)
            .padding([6.0, 10.0])
            .on_press(Message::SelectChosen(option.value.clone()))
            .style(style::sidebar_item(is_selected));
            list = list.push(item);
        }
    }

    let panel = container(
        column![
            header,
            input,
            scrollable(list)
                .style(style::scrollable)
                .height(Length::Fixed(list_height)),
        ]
        .spacing(style::SPACE_SM)
        .width(Length::Fill),
    )
    .padding(style::SPACE_MD)
    .max_width(480.0)
    .style(style::overlay_panel);

    container(panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(48)
        .center_x(Length::Fill)
        .style(style::scrim)
        .into()
}

/// Renders the closed select control that opens the searchable overlay.
pub fn field<'a>(
    label: impl Into<String>,
    is_placeholder: bool,
    width: impl Into<Length>,
    on_open: Message,
) -> Element<'a, Message> {
    let label = label.into();
    let label_style = if is_placeholder {
        style::text_muted
    } else {
        style::text_primary
    };
    button(
        container(
            row![
                text(label).size(style::TEXT_BODY).style(label_style),
                Space::new().width(Length::Fill),
                text("▾").size(style::TEXT_CAPTION).style(style::text_muted),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill),
    )
    .width(width.into())
    .padding([6.0, 10.0])
    .on_press(on_open)
    .style(style::select_field)
    .into()
}
