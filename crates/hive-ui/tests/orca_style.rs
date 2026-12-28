//! Palette, token, style, contrast and headless render tests for the hive-ui design
//! system (U1).

use hive_core::Config;
use hive_ui::app::App;
use hive_ui::style;
use hive_ui::theme::{theme, Appearance, ThemeState, ORCA_DARK, ORCA_LIGHT};
use iced::theme::{Base, Palette};
use iced::widget::{button, pick_list, scrollable, text_input};
use iced::{Background, Color, Font, Theme};

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
}

fn bg_color(background: Background) -> Color {
    match background {
        Background::Color(color) => color,
        Background::Gradient(_) => Color::TRANSPARENT,
    }
}

fn optional_bg_color(background: Option<Background>) -> Color {
    background.map(bg_color).unwrap_or(Color::TRANSPARENT)
}

#[test]
fn orca_palettes_match_reference() {
    assert_eq!(
        ORCA_DARK,
        Palette {
            background: rgb(0x0b, 0x0c, 0x10),
            text: rgb(0xf5, 0xf6, 0xf8),
            primary: rgb(0xff, 0x00, 0x55),
            success: rgb(0x00, 0xe6, 0x76),
            warning: rgb(0xff, 0xb0, 0x20),
            danger: rgb(0xff, 0x4d, 0x5e),
        }
    );
    assert_eq!(
        ORCA_LIGHT,
        Palette {
            background: rgb(0xff, 0xff, 0xff),
            text: rgb(0x17, 0x18, 0x1c),
            primary: rgb(0xc8, 0x10, 0x3f),
            success: rgb(0x00, 0x80, 0x3f),
            warning: rgb(0xa3, 0x52, 0x00),
            danger: rgb(0xc7, 0x00, 0x3b),
        }
    );
}

#[test]
fn local_theme_toggles_between_orca_dark_and_light() {
    let mut state = ThemeState::local();
    assert_eq!(state.appearance(), Appearance::Dark);
    assert_eq!(state.palette(), ORCA_DARK);

    state.toggle();
    assert_eq!(state.appearance(), Appearance::Light);
    assert_eq!(state.palette(), ORCA_LIGHT);

    state.toggle();
    assert_eq!(state.appearance(), Appearance::Dark);
    assert_eq!(state.palette(), ORCA_DARK);
}

#[test]
fn free_theme_returns_orca_without_filesystem() {
    let dark: Theme = theme(Appearance::Dark);
    let palette = dark.palette();
    assert_eq!(palette.background, rgb(0x0b, 0x0c, 0x10));
    assert_eq!(palette.primary, rgb(0xff, 0x00, 0x55));
    assert_eq!(palette.text, rgb(0xf5, 0xf6, 0xf8));

    let light = theme(Appearance::Light);
    assert_eq!(light.palette(), ORCA_LIGHT);
    assert_eq!(dark.name(), "Orca");
    assert_eq!(light.name(), "Orca");
}

#[test]
fn button_styles_match_orca_tokens() {
    let theme = theme(Appearance::Dark);

    let primary = style::primary_button(&theme, button::Status::Active);
    assert_eq!(primary.background, Some(Background::Color(style::PRIMARY)));
    assert_eq!(primary.text_color, style::PRIMARY_FG);
    assert_eq!(primary.border.width, 0.0);

    let ghost = style::ghost_button(&theme, button::Status::Active);
    assert_eq!(ghost.background, None);
    assert_eq!(ghost.text_color, style::FG_MUTED);

    let ghost_hover = style::ghost_button(&theme, button::Status::Hovered);
    assert_eq!(
        ghost_hover.background,
        Some(Background::Color(style::ACCENT))
    );
    assert_eq!(ghost_hover.text_color, style::FG);

    let secondary = style::secondary_button(&theme, button::Status::Hovered);
    assert_eq!(secondary.background, Some(Background::Color(style::ACCENT)));
    assert_eq!(secondary.border.color, style::BORDER);

    let tab = style::tab_button(true)(&theme, button::Status::Active);
    assert_eq!(tab.background, Some(Background::Color(style::DARK.raised)));
    assert_eq!(tab.text_color, style::TAB_ACTIVE_FG);

    let inactive_tab = style::tab_button(false)(&theme, button::Status::Active);
    assert_eq!(inactive_tab.background, None);
    assert_eq!(inactive_tab.text_color, style::DARK.tab_inactive_fg);
    let hovered_inactive_tab = style::tab_button(false)(&theme, button::Status::Hovered);
    assert_eq!(
        hovered_inactive_tab.background,
        Some(Background::Color(style::ACCENT))
    );
}

#[test]
fn sidebar_item_style_highlights_selected_row() {
    let theme = theme(Appearance::Dark);
    let selected = style::sidebar_item(true)(&theme, button::Status::Active);
    assert_eq!(
        selected.background,
        Some(Background::Color(style::SELECTED))
    );
    assert_eq!(selected.text_color, style::FG);
    assert_eq!(selected.border.color, style::DARK.border_strong);
    assert_eq!(selected.border.width, 1.0);

    let plain = style::sidebar_item(false)(&theme, button::Status::Active);
    assert_eq!(plain.background, None);
    assert_eq!(plain.text_color, style::SIDEBAR_FG);
}

#[test]
fn container_styles_match_orca_surfaces() {
    let theme = theme(Appearance::Dark);

    let panel = style::panel(&theme);
    assert_eq!(panel.background, Some(Background::Color(style::BG)));
    assert_eq!(panel.border.color, style::BORDER);
    assert_eq!(panel.border.width, 1.0);

    let sidebar = style::sidebar(&theme);
    assert_eq!(sidebar.background, Some(Background::Color(style::SIDEBAR)));
    assert_eq!(sidebar.border.color, style::SIDEBAR_BORDER);

    let card = style::card(&theme);
    assert_eq!(card.background, Some(Background::Color(style::SURFACE)));
    assert_eq!(card.border.color, style::DARK.card_border);
    assert_eq!(card.border.width, 1.0);

    let overlay = style::overlay_panel(&theme);
    assert_eq!(overlay.background, Some(Background::Color(style::POPOVER)));
    assert_eq!(overlay.border.color, style::DARK.border_strong);
    assert_eq!(overlay.border.width, 1.0);
    assert!(overlay.shadow.blur_radius > 0.0);

    let scrim = style::scrim(&theme);
    let color = optional_bg_color(scrim.background);
    assert!((color.a - 0.55).abs() < 0.001);
    assert_eq!(scrim.border.width, 0.0);
}

#[test]
fn input_and_pick_list_styles_match_orca() {
    let theme = theme(Appearance::Dark);

    let unfocused = style::input(&theme, text_input::Status::Active);
    assert_eq!(bg_color(unfocused.background), style::DARK.input_bg);
    assert_eq!(unfocused.border.color, style::BORDER);
    assert_eq!(unfocused.value, style::FG);
    assert_eq!(unfocused.placeholder, style::FG_MUTED);
    assert_eq!(unfocused.selection, style::SELECTION);

    let focused = style::input(&theme, text_input::Status::Focused { is_hovered: false });
    assert_eq!(focused.border.color, style::LINK);

    let pick = style::pick_list(&theme, pick_list::Status::Active);
    assert_eq!(bg_color(pick.background), style::POPOVER);
    assert_eq!(pick.border.color, style::BORDER);
    assert_eq!(pick.text_color, style::FG);
    assert_eq!(pick.placeholder_color, style::FG_MUTED);
    assert_eq!(pick.handle_color, style::FG_MUTED);
}

#[test]
fn select_field_uses_input_background_and_selection_tokens() {
    let theme = theme(Appearance::Dark);

    let active = style::select_field(&theme, button::Status::Active);
    assert_eq!(
        active.background,
        Some(Background::Color(style::DARK.input_bg))
    );
    assert_eq!(active.text_color, style::FG);
    assert_eq!(active.border.color, style::BORDER);

    let hovered = style::select_field(&theme, button::Status::Hovered);
    assert_eq!(
        hovered.background,
        Some(Background::Color(style::DARK.input_bg))
    );

    let pressed = style::select_field(&theme, button::Status::Pressed);
    assert_eq!(
        pressed.background,
        Some(Background::Color(style::DARK.selection))
    );

    let disabled = style::select_field(&theme, button::Status::Disabled);
    assert_eq!(
        disabled.background,
        Some(Background::Color(style::DARK.input_bg))
    );
    assert_eq!(disabled.text_color, style::FG_MUTED);
}

#[test]
fn scrollable_and_pane_grid_styles_match_orca() {
    let theme = theme(Appearance::Dark);

    let scroll = style::scrollable(
        &theme,
        scrollable::Status::Active {
            is_horizontal_scrollbar_disabled: false,
            is_vertical_scrollbar_disabled: false,
        },
    );
    assert!(scroll.container.background.is_none());
    assert!(scroll.vertical_rail.background.is_some());
    assert_eq!(
        bg_color(scroll.vertical_rail.scroller.background),
        style::ACCENT
    );
    assert_eq!(
        scroll.vertical_rail.scroller.border.color,
        style::DARK.border_strong
    );

    let grid = style::pane_grid(&theme);
    assert_eq!(grid.picked_split.color, style::BORDER);
    assert_eq!(grid.hovered_split.color, style::LINK);
}

#[test]
fn pill_and_badge_styles_are_translucent_and_rounded() {
    let theme = theme(Appearance::Dark);
    let color = style::SUCCESS;

    let pill = style::pill(color)(&theme);
    assert_eq!(pill.text_color, Some(color));
    let background = optional_bg_color(pill.background);
    assert!((background.r - color.r).abs() < 0.001);
    assert!((background.g - color.g).abs() < 0.001);
    assert!((background.b - color.b).abs() < 0.001);
    assert!((background.a - 0.16).abs() < 0.001);
    assert_eq!(pill.border.radius.top_left, style::RADIUS_PILL);

    let badge = style::badge_style(color)(&theme);
    assert_eq!(badge.text_color, Some(color));
    assert_eq!(badge.background, pill.background);
}

#[test]
fn markdown_settings_use_monospace_13px_and_teal_links() {
    let theme = theme(Appearance::Dark);
    let settings = style::markdown_settings(&theme);
    assert_eq!(settings.style.font, Font::MONOSPACE);
    assert_eq!(settings.style.inline_code_font, Font::MONOSPACE);
    assert_eq!(settings.style.code_block_font, Font::MONOSPACE);
    assert_eq!(settings.style.link_color, style::LINK);
    assert_eq!(settings.text_size.0, 13.0);
    assert_eq!(settings.code_size.0, 12.0);
    assert_eq!(settings.spacing.0, 6.0);
    assert_eq!(settings.style.inline_code_padding.left, 2.0);
}

fn luminance(color: Color) -> f32 {
    fn linear(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn assert_color_eq(actual: Color, expected: Color) {
    assert!(
        (actual.r - expected.r).abs() < 0.001,
        "{actual:?} != {expected:?}"
    );
    assert!(
        (actual.g - expected.g).abs() < 0.001,
        "{actual:?} != {expected:?}"
    );
    assert!(
        (actual.b - expected.b).abs() < 0.001,
        "{actual:?} != {expected:?}"
    );
    assert!(
        (actual.a - expected.a).abs() < 0.001,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn dark_and_light_tokens_match_design_table() {
    let dark = style::DARK;
    assert_eq!(dark.bg, rgb(0x0b, 0x0c, 0x10));
    assert_eq!(dark.sidebar, rgb(0x0f, 0x10, 0x14));
    assert_eq!(dark.popover, rgb(0x1a, 0x1d, 0x24));
    assert_eq!(dark.surface, rgb(0x16, 0x18, 0x1d));
    assert_eq!(dark.raised, rgb(0x1c, 0x1f, 0x26));
    assert_eq!(dark.input_bg, rgb(0x0b, 0x0c, 0x10));
    assert_eq!(dark.border, rgb(0x24, 0x26, 0x2d));
    assert_eq!(dark.border_strong, rgb(0x30, 0x33, 0x3c));
    assert_eq!(dark.sidebar_border, rgb(0x24, 0x26, 0x2d));
    assert_eq!(dark.accent, rgb(0x1c, 0x1f, 0x26));
    assert_eq!(dark.selected, rgb(0x23, 0x26, 0x2f));
    assert_color_eq(dark.selection, Color::from_rgba8(0xff, 0x00, 0x55, 0.30));
    assert_eq!(dark.inline_code_bg, rgb(0x1c, 0x1f, 0x26));
    assert_eq!(dark.card_border, rgb(0x24, 0x26, 0x2d));
    assert_eq!(dark.primary, rgb(0xff, 0x00, 0x55));
    assert_eq!(dark.primary_fg, rgb(0x16, 0x00, 0x0a));
    assert_eq!(dark.fg, rgb(0xf5, 0xf6, 0xf8));
    assert_eq!(dark.fg_secondary, rgb(0xb8, 0xbc, 0xc7));
    assert_eq!(dark.fg_muted, rgb(0x86, 0x8b, 0x99));
    assert_eq!(dark.sidebar_fg, rgb(0xb8, 0xbc, 0xc7));
    assert_eq!(dark.chat_muted_fg, rgb(0x86, 0x8b, 0x99));
    assert_eq!(dark.tab_inactive_fg, rgb(0xb8, 0xbc, 0xc7));
    assert_eq!(dark.tab_active_fg, rgb(0xf5, 0xf6, 0xf8));
    assert_eq!(dark.link, rgb(0x00, 0xe0, 0xb0));
    assert_eq!(dark.success, rgb(0x00, 0xe6, 0x76));
    assert_eq!(dark.warning, rgb(0xff, 0xb0, 0x20));
    assert_eq!(dark.danger, rgb(0xff, 0x4d, 0x5e));
    assert_eq!(dark.info, rgb(0x4d, 0xa3, 0xff));
    assert_eq!(dark.violet, rgb(0xa9, 0x7b, 0xff));
    assert_eq!(dark.disabled, rgb(0x75, 0x7b, 0x8a));

    let light = style::LIGHT;
    assert_eq!(light.bg, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.sidebar, rgb(0xf4, 0xf4, 0xf6));
    assert_eq!(light.popover, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.surface, rgb(0xfa, 0xfa, 0xfa));
    assert_eq!(light.raised, rgb(0xf0, 0xf1, 0xf3));
    assert_eq!(light.input_bg, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.border, rgb(0xe5, 0xe7, 0xeb));
    assert_eq!(light.border_strong, rgb(0xc9, 0xcc, 0xd3));
    assert_eq!(light.sidebar_border, rgb(0xe5, 0xe7, 0xeb));
    assert_eq!(light.accent, rgb(0xf0, 0xf1, 0xf3));
    assert_eq!(light.selected, rgb(0xe9, 0xea, 0xee));
    assert_color_eq(light.selection, Color::from_rgba8(0xc8, 0x10, 0x3f, 0.18));
    assert_eq!(light.inline_code_bg, rgb(0xf1, 0xf2, 0xf4));
    assert_eq!(light.card_border, rgb(0xe5, 0xe7, 0xeb));
    assert_eq!(light.primary, rgb(0xc8, 0x10, 0x3f));
    assert_eq!(light.primary_fg, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.fg, rgb(0x17, 0x18, 0x1c));
    assert_eq!(light.fg_secondary, rgb(0x5b, 0x60, 0x6d));
    assert_eq!(light.fg_muted, rgb(0x66, 0x6b, 0x78));
    assert_eq!(light.sidebar_fg, rgb(0x5b, 0x60, 0x6d));
    assert_eq!(light.chat_muted_fg, rgb(0x66, 0x6b, 0x78));
    assert_eq!(light.tab_inactive_fg, rgb(0x5b, 0x60, 0x6d));
    assert_eq!(light.tab_active_fg, rgb(0x17, 0x18, 0x1c));
    assert_eq!(light.link, rgb(0x00, 0x78, 0x5f));
    assert_eq!(light.success, rgb(0x00, 0x80, 0x3f));
    assert_eq!(light.warning, rgb(0xa3, 0x52, 0x00));
    assert_eq!(light.danger, rgb(0xc7, 0x00, 0x3b));
    assert_eq!(light.info, rgb(0x00, 0x6e, 0x9c));
    assert_eq!(light.violet, rgb(0x7a, 0x3f, 0xc0));
    assert_eq!(light.disabled, rgb(0x80, 0x85, 0x90));
}

#[test]
fn legacy_dark_aliases_stay_equal_to_dark_tokens() {
    assert_eq!(style::BG, style::DARK.bg);
    assert_eq!(style::FG, style::DARK.fg);
    assert_eq!(style::FG_MUTED, style::DARK.fg_muted);
    assert_eq!(style::SIDEBAR_FG, style::DARK.sidebar_fg);
    assert_eq!(style::PRIMARY, style::DARK.primary);
    assert_eq!(style::PRIMARY_FG, style::DARK.primary_fg);
    assert_eq!(style::LINK, style::DARK.link);
    assert_eq!(style::SUCCESS, style::DARK.success);
    assert_eq!(style::WARNING, style::DARK.warning);
    assert_eq!(style::DANGER, style::DARK.danger);
    assert_eq!(style::INFO, style::DARK.info);
    assert_eq!(style::VIOLET, style::DARK.violet);
    assert_eq!(style::DISABLED, style::DARK.disabled);
    assert_eq!(style::SURFACE, style::DARK.surface);
    assert_eq!(style::SIDEBAR, style::DARK.sidebar);
    assert_eq!(style::POPOVER, style::DARK.popover);
    assert_eq!(style::BORDER, style::DARK.border);
    assert_eq!(style::SIDEBAR_BORDER, style::DARK.sidebar_border);
    assert_eq!(style::ACCENT, style::DARK.accent);
    assert_eq!(style::SELECTED, style::DARK.selected);
    assert_eq!(style::SELECTION, style::DARK.selection);
    assert_eq!(style::TAB_ACTIVE_FG, style::DARK.tab_active_fg);
    assert_eq!(style::FONT_MONO, Font::MONOSPACE);
    assert_eq!(style::RADIUS_SMALL, 6.0);
    assert_eq!(style::RADIUS_PANEL, 8.0);
    assert_eq!(style::RADIUS_DIALOG, 10.0);
    assert_eq!(style::RADIUS_PILL, 999.0);
}

#[test]
fn typography_and_spacing_scales_match_design() {
    assert_eq!(style::TEXT_PAGE_TITLE, 20.0);
    assert_eq!(style::TEXT_TITLE, 16.0);
    assert_eq!(style::TEXT_HEADING, 15.0);
    assert_eq!(style::TEXT_BODY, 14.0);
    assert_eq!(style::TEXT_SECONDARY, 13.0);
    assert_eq!(style::TEXT_CAPTION, 12.0);
    assert_eq!(style::TEXT_MIN, 11.0);
    assert_eq!(style::SPACE_XS, 4.0);
    assert_eq!(style::SPACE_SM, 8.0);
    assert_eq!(style::SPACE_MD, 12.0);
    assert_eq!(style::SPACE_LG, 16.0);
    assert_eq!(style::SPACE_XL, 24.0);
}

#[test]
fn tokens_resolve_per_appearance() {
    let dark = theme(Appearance::Dark);
    let light = theme(Appearance::Light);
    assert_eq!(style::tokens(&dark), style::DARK);
    assert_eq!(style::tokens(&light), style::LIGHT);
    assert_ne!(style::DARK.bg, style::LIGHT.bg);
    assert_eq!(style::tokens(&dark), style::DARK);
    assert_ne!(style::LIGHT.fg, style::DARK.fg);
}

#[test]
fn light_theme_styles_match_light_tokens() {
    let light_theme = theme(Appearance::Light);

    let panel = style::panel(&light_theme);
    assert_eq!(panel.background, Some(Background::Color(style::LIGHT.bg)));
    assert_eq!(panel.border.color, style::LIGHT.border);
    assert_eq!(panel.text_color, Some(style::LIGHT.fg));

    let text = style::text_primary(&light_theme);
    assert_eq!(text.color, Some(style::LIGHT.fg));
    assert_eq!(
        style::text_secondary(&light_theme).color,
        Some(style::LIGHT.fg_secondary)
    );
    assert_eq!(
        style::text_muted(&light_theme).color,
        Some(style::LIGHT.fg_muted)
    );
    assert_eq!(
        style::text_sidebar(&light_theme).color,
        Some(style::LIGHT.sidebar_fg)
    );
    assert_eq!(
        style::text_accent(&light_theme).color,
        Some(style::LIGHT.primary)
    );

    let unfocused = style::input(&light_theme, text_input::Status::Active);
    assert_eq!(bg_color(unfocused.background), style::LIGHT.input_bg);
    assert_eq!(unfocused.border.color, style::LIGHT.border);
    assert_eq!(unfocused.value, style::LIGHT.fg);
    assert_eq!(unfocused.placeholder, style::LIGHT.fg_muted);
    assert_eq!(unfocused.selection, style::LIGHT.selection);

    let focused = style::input(
        &light_theme,
        text_input::Status::Focused { is_hovered: false },
    );
    assert_eq!(focused.border.color, style::LIGHT.link);

    let sidebar = style::sidebar(&light_theme);
    assert_eq!(
        sidebar.background,
        Some(Background::Color(style::LIGHT.sidebar))
    );
    assert_eq!(sidebar.border.color, style::LIGHT.sidebar_border);
    let card = style::card(&light_theme);
    assert_eq!(
        card.background,
        Some(Background::Color(style::LIGHT.surface))
    );
    assert_eq!(card.border.color, style::LIGHT.card_border);
    let overlay = style::overlay_panel(&light_theme);
    assert_eq!(
        overlay.background,
        Some(Background::Color(style::LIGHT.popover))
    );
    assert_eq!(overlay.border.color, style::LIGHT.border_strong);

    // Dark equivalents keep resolving to the dark token set.
    let dark_theme = theme(Appearance::Dark);
    assert_eq!(
        style::panel(&dark_theme).background,
        Some(Background::Color(style::DARK.bg))
    );
    assert_eq!(style::text_primary(&dark_theme).color, Some(style::DARK.fg));
    let dark_input = style::input(&dark_theme, text_input::Status::Active);
    assert_eq!(bg_color(dark_input.background), style::DARK.input_bg);
    assert_eq!(dark_input.border.color, style::DARK.border);
}

#[test]
fn appearance_text_stays_legible_in_both_themes() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        let theme = theme(appearance);
        let tokens = style::tokens(&theme);
        assert!(
            (luminance(tokens.fg) - luminance(tokens.bg)).abs() > 0.5,
            "foreground and background must contrast in {appearance:?}"
        );
        assert_eq!(
            style::text_primary(&theme).color,
            Some(tokens.fg),
            "primary text must follow the theme in {appearance:?}"
        );
        assert_eq!(
            style::text_secondary(&theme).color,
            Some(tokens.fg_secondary),
            "secondary text must follow the theme in {appearance:?}"
        );
        assert_eq!(
            style::text_accent(&theme).color,
            Some(tokens.primary),
            "accent text must use the primary accent in {appearance:?}"
        );
        let settings = style::markdown_settings(&theme);
        assert_eq!(settings.style.link_color, tokens.link);
        assert_eq!(
            match settings.style.inline_code_highlight.background {
                Background::Color(color) => color,
                Background::Gradient(_) => Color::TRANSPARENT,
            },
            tokens.inline_code_bg
        );
    }
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let a = luminance(first);
    let b = luminance(second);
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

#[test]
fn text_and_primary_meet_wcag_aa_contrast_in_both_themes() {
    for (name, tokens) in [("dark", style::DARK), ("light", style::LIGHT)] {
        let foregrounds = [
            ("fg", tokens.fg),
            ("fg_secondary", tokens.fg_secondary),
            ("fg_muted", tokens.fg_muted),
        ];
        let backgrounds = [
            ("bg", tokens.bg),
            ("sidebar", tokens.sidebar),
            ("surface", tokens.surface),
        ];
        for (fg_label, fg) in foregrounds {
            for (bg_label, bg) in backgrounds {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{name}: {fg_label} on {bg_label} contrast {ratio:.2} is below 4.5"
                );
            }
        }
        for (bg_label, bg) in [("bg", tokens.bg), ("surface", tokens.surface)] {
            let ratio = contrast_ratio(tokens.primary, bg);
            assert!(
                ratio >= 4.5,
                "{name}: primary on {bg_label} contrast {ratio:.2} is below 4.5"
            );
        }
    }

    let light = style::LIGHT;
    assert_eq!(light.primary_fg, rgb(0xff, 0xff, 0xff));
    let ratio = contrast_ratio(light.primary_fg, light.primary);
    assert!(
        ratio >= 4.5,
        "light: primary_fg on primary contrast {ratio:.2} is below 4.5"
    );
}

#[test]
fn update_pill_uses_primary_tokens_with_accessible_contrast() {
    for (name, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
        let active_theme = theme(appearance);
        let tokens = style::tokens(&active_theme);
        let active = style::update_pill(&active_theme, button::Status::Active);
        assert_eq!(
            active.background,
            Some(Background::Color(tokens.primary)),
            "{name}"
        );
        assert_eq!(active.text_color, tokens.primary_fg, "{name}");
        assert_eq!(active.border.radius.top_left, style::RADIUS_PILL, "{name}");
        let ratio = contrast_ratio(active.text_color, tokens.primary);
        assert!(
            ratio >= 4.5,
            "{name}: update pill text contrast {ratio:.2} on primary is below 4.5"
        );
        let hovered = style::update_pill(&active_theme, button::Status::Hovered);
        assert_eq!(hovered.text_color, tokens.primary_fg, "{name}");
        let pressed = style::update_pill(&active_theme, button::Status::Pressed);
        assert_eq!(pressed.text_color, tokens.primary_fg, "{name}");
    }
}

#[test]
fn light_pill_darkens_bright_text_but_keeps_tint() {
    let light_theme = theme(Appearance::Light);
    let dark_theme = theme(Appearance::Dark);
    let bright = style::SUCCESS;

    let dark_pill = style::pill(bright)(&dark_theme);
    assert_eq!(dark_pill.text_color, Some(bright));

    let light_pill = style::pill(bright)(&light_theme);
    let text_color = light_pill.text_color.expect("pill text color");
    assert!(luminance(text_color) < luminance(bright));
    let background = optional_bg_color(light_pill.background);
    assert!((background.r - bright.r).abs() < 0.001);
    assert!((background.a - 0.16).abs() < 0.001);

    // Already-dark accents are left untouched.
    let dark_accent = style::LIGHT.danger;
    assert_eq!(
        style::pill(dark_accent)(&light_theme).text_color,
        Some(dark_accent)
    );
}

#[test]
fn local_app_uses_orca_and_renders_headless() {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let app = App::local(config);
    assert_eq!(app.theme().palette(), ORCA_DARK);
    assert!(hive_ui::headless::headless_smoke_nodes() > 0);
}
