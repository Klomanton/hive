//! Top navigation bar (wave U2a): brand block, workspace section tabs, page titles/actions,
//! the update-available pill and the theme/settings icon buttons.

use iced::widget::{button, column, container, row, text, Space};
use iced::{font, Alignment, Element, Font, Length};

use crate::app::{AppPage, Message, SIDEBAR_WIDTH, TOOLBAR_HEIGHT};
use crate::i18n;
use crate::icons;
use crate::style;

/// Renders the topbar for `page`; `light` selects the sun/moon theme-toggle icon and
/// `update` is the latest available version shown as a pill before the icon buttons.
pub fn view<'a>(page: AppPage, light: bool, update: Option<&str>) -> Element<'a, Message> {
    let theme_icon = if light { icons::sun() } else { icons::moon() };
    let mut actions = row![].spacing(style::SPACE_XS).align_y(Alignment::Center);
    if let Some(latest) = update {
        actions = actions.push(update_chip(latest));
    }
    actions = actions
        .push(icon_button(theme_icon, Message::ToggleTheme))
        .push(icon_button(icons::settings(), Message::OpenSettings));

    let bar = container(
        row![
            brand_block(),
            page_content(page),
            Space::new().width(Length::Fill),
            actions,
        ]
        .width(Length::Fill)
        .height(Length::Fixed(TOOLBAR_HEIGHT - 1.0))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(style::header);

    let divider = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::divider);

    column![bar, divider]
        .width(Length::Fill)
        .height(Length::Fixed(TOOLBAR_HEIGHT))
        .spacing(0)
        .into()
}

fn brand_block<'a>() -> Element<'a, Message> {
    let badge = container(
        text("h")
            .size(style::TEXT_BODY)
            .font(semibold())
            .style(style::text_on_primary),
    )
    .center(Length::Fixed(20.0))
    .style(style::brand_badge);

    let block = row![
        badge,
        text(i18n::app_title())
            .size(style::TEXT_HEADING)
            .font(semibold())
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_SM)
    .align_y(Alignment::Center);

    container(block)
        .width(Length::Fixed(SIDEBAR_WIDTH))
        .padding([0.0, style::SPACE_MD])
        .into()
}

fn page_content<'a>(page: AppPage) -> Element<'a, Message> {
    match page {
        AppPage::Workspace => workspace_tabs(),
        AppPage::History => page_header(
            i18n::history_back(),
            Message::CloseHistory,
            i18n::history_title(),
            None,
        ),
        AppPage::Subs => page_header(
            i18n::subs_back(),
            Message::CloseSubs,
            i18n::subs_title(),
            Some((i18n::subs_refresh(), Message::RefreshSubs)),
        ),
        AppPage::Modules => page_header(
            i18n::modules_back(),
            Message::CloseModules,
            i18n::modules_title(),
            Some((i18n::modules_refresh(), Message::RefreshModules)),
        ),
        AppPage::Terminal => page_header(
            i18n::terminal_back(),
            Message::CloseTerminal,
            i18n::terminal_title(),
            Some((i18n::terminal_open(), Message::TerminalOpenTab)),
        ),
    }
}

fn workspace_tabs<'a>() -> Element<'a, Message> {
    row![
        section_tab(i18n::sessions_button(), true, Message::OpenWorkspace),
        section_tab(i18n::history_button(), false, Message::OpenHistory),
        section_tab(i18n::modules_button(), false, Message::OpenModules),
        section_tab(i18n::subs_button(), false, Message::OpenSubs),
        section_tab(i18n::terminal_button(), false, Message::OpenTerminal),
    ]
    .spacing(style::SPACE_XS)
    .align_y(Alignment::Center)
    .into()
}

fn section_tab<'a>(label: &'a str, active: bool, message: Message) -> Element<'a, Message> {
    button(
        text(label)
            .size(style::TEXT_SECONDARY)
            .font(tab_font(active))
            .style(if active {
                style::text_primary
            } else {
                style::text_secondary
            }),
    )
    .on_press(message)
    .padding([6.0, 10.0])
    .style(style::nav_tab(active))
    .into()
}

fn page_header<'a>(
    back_label: &'a str,
    back_message: Message,
    title: &'a str,
    action: Option<(&'a str, Message)>,
) -> Element<'a, Message> {
    let mut items = row![
        ghost_action(back_label, back_message),
        text(title)
            .size(style::TEXT_HEADING)
            .font(semibold())
            .style(style::text_primary),
    ]
    .spacing(style::SPACE_MD)
    .align_y(Alignment::Center);

    if let Some((label, message)) = action {
        items = items.push(ghost_action(label, message));
    }

    items.into()
}

fn update_chip<'a>(latest: &str) -> Element<'a, Message> {
    button(
        row![
            icons::bell().size(13).style(style::text_on_primary),
            text(i18n::update_chip(latest))
                .size(style::TEXT_CAPTION)
                .font(semibold()),
        ]
        .spacing(style::SPACE_XS)
        .align_y(Alignment::Center),
    )
    .on_press(Message::OpenUpdateDialog)
    .padding([4.0, 10.0])
    .style(style::update_pill)
    .into()
}

fn ghost_action<'a>(label: &'a str, message: Message) -> Element<'a, Message> {
    button(
        text(label)
            .size(style::TEXT_BODY)
            .style(style::text_secondary),
    )
    .on_press(message)
    .padding([6.0, 10.0])
    .style(style::ghost_button)
    .into()
}

fn icon_button<'a>(icon: icons::Icon, message: Message) -> Element<'a, Message> {
    button(container(icon.size(16).style(style::text_muted)).center(Length::Fill))
        .on_press(message)
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(30.0))
        .padding(0)
        .style(style::ghost_button)
        .into()
}

fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}

fn tab_font(active: bool) -> Font {
    if active {
        semibold()
    } else {
        Font::DEFAULT
    }
}
