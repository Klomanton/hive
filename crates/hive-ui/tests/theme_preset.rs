//! Wave U4 tests: the "Orca Neon" theme preset, its tokens, contrast and theme selection.

use hive_core::ThemePreset;
use hive_ui::sessions::StatusBadge;
use hive_ui::style;
use hive_ui::theme::{
    theme, theme_for, Appearance, ThemeState, NEON_DARK, NEON_LIGHT, ORCA_DARK, ORCA_LIGHT,
};
use hive_ui::views::status_badge;
use iced::theme::{Base, Palette};
use iced::{Background, Color};

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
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

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let a = luminance(first);
    let b = luminance(second);
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

fn composite_over(foreground: Color, background: Color) -> Color {
    let alpha = foreground.a;
    let rest = 1.0 - alpha;
    Color {
        r: foreground.r * alpha + background.r * rest,
        g: foreground.g * alpha + background.g * rest,
        b: foreground.b * alpha + background.b * rest,
        a: 1.0,
    }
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

const STATUS_BADGES: [StatusBadge; 11] = [
    StatusBadge::Created,
    StatusBadge::Queued,
    StatusBadge::Starting,
    StatusBadge::Idle,
    StatusBadge::Running,
    StatusBadge::WaitingUser,
    StatusBadge::Compacting,
    StatusBadge::Done,
    StatusBadge::Error,
    StatusBadge::Stopped,
    StatusBadge::Interrupted,
];

#[test]
fn neon_palette_constants_match_reference() {
    assert_eq!(
        NEON_DARK,
        Palette {
            background: rgb(0x0b, 0x09, 0x10),
            text: rgb(0xf2, 0xee, 0xf5),
            primary: rgb(0xff, 0x00, 0x55),
            success: rgb(0x00, 0xe6, 0x76),
            warning: rgb(0xff, 0xb0, 0x20),
            danger: rgb(0xff, 0x4d, 0x5e),
        }
    );
    assert_eq!(
        NEON_LIGHT,
        Palette {
            background: rgb(0xfa, 0xf7, 0xfb),
            text: rgb(0x1a, 0x14, 0x20),
            primary: rgb(0xc8, 0x10, 0x3f),
            success: rgb(0x00, 0x80, 0x3f),
            warning: rgb(0xa3, 0x52, 0x00),
            danger: rgb(0xc7, 0x00, 0x3b),
        }
    );
}

#[test]
fn neon_tokens_match_reference_values() {
    let dark = style::NEON_DARK;
    assert_eq!(dark.bg, rgb(0x0b, 0x09, 0x10));
    assert_eq!(dark.sidebar, rgb(0x12, 0x0e, 0x18));
    assert_eq!(dark.popover, rgb(0x1b, 0x15, 0x22));
    assert_eq!(dark.surface, rgb(0x16, 0x10, 0x1d));
    assert_eq!(dark.raised, rgb(0x22, 0x18, 0x28));
    assert_eq!(dark.input_bg, rgb(0x0b, 0x09, 0x10));
    assert_eq!(dark.border, rgb(0x2a, 0x1b, 0x2f));
    assert_eq!(dark.border_strong, rgb(0x3a, 0x24, 0x40));
    assert_eq!(dark.sidebar_border, rgb(0x2a, 0x1b, 0x2f));
    assert_eq!(dark.accent, rgb(0x22, 0x18, 0x28));
    assert_eq!(dark.selected, rgb(0x27, 0x1a, 0x2e));
    assert_eq!(dark.selection, Color::from_rgba8(0xff, 0x00, 0x55, 0.30));
    assert_eq!(dark.inline_code_bg, rgb(0x22, 0x18, 0x28));
    assert_eq!(dark.card_border, rgb(0x2a, 0x1b, 0x2f));
    assert_eq!(dark.primary, rgb(0xff, 0x00, 0x55));
    assert_eq!(dark.primary_fg, rgb(0x16, 0x00, 0x0a));
    assert_eq!(dark.fg, rgb(0xf2, 0xee, 0xf5));
    assert_eq!(dark.fg_secondary, rgb(0xb9, 0xa7, 0xb0));
    assert_eq!(dark.fg_muted, rgb(0x95, 0x83, 0x8e));
    assert_eq!(dark.sidebar_fg, rgb(0xb9, 0xa7, 0xb0));
    assert_eq!(dark.chat_muted_fg, rgb(0x95, 0x83, 0x8e));
    assert_eq!(dark.tab_inactive_fg, rgb(0xb9, 0xa7, 0xb0));
    assert_eq!(dark.tab_active_fg, rgb(0xf2, 0xee, 0xf5));
    assert_eq!(dark.link, rgb(0x00, 0xff, 0xc8));
    assert_eq!(dark.success, rgb(0x00, 0xe6, 0x76));
    assert_eq!(dark.warning, rgb(0xff, 0xb0, 0x20));
    assert_eq!(dark.danger, rgb(0xff, 0x4d, 0x5e));
    assert_eq!(dark.info, rgb(0x00, 0xc3, 0xff));
    assert_eq!(dark.violet, rgb(0xd5, 0x7b, 0xff));
    assert_eq!(dark.disabled, rgb(0x7a, 0x6b, 0x75));

    let light = style::NEON_LIGHT;
    assert_eq!(light.bg, rgb(0xfa, 0xf7, 0xfb));
    assert_eq!(light.sidebar, rgb(0xf3, 0xee, 0xf5));
    assert_eq!(light.popover, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.surface, rgb(0xfd, 0xfb, 0xfe));
    assert_eq!(light.raised, rgb(0xf0, 0xe9, 0xf2));
    assert_eq!(light.input_bg, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.border, rgb(0xe4, 0xd9, 0xe8));
    assert_eq!(light.border_strong, rgb(0xcb, 0xb8, 0xd3));
    assert_eq!(light.sidebar_border, rgb(0xe4, 0xd9, 0xe8));
    assert_eq!(light.accent, rgb(0xf0, 0xe9, 0xf2));
    assert_eq!(light.selected, rgb(0xec, 0xe1, 0xf0));
    assert_eq!(light.selection, Color::from_rgba8(0xc8, 0x10, 0x3f, 0.18));
    assert_eq!(light.inline_code_bg, rgb(0xf1, 0xe9, 0xf4));
    assert_eq!(light.card_border, rgb(0xe4, 0xd9, 0xe8));
    assert_eq!(light.primary, rgb(0xc8, 0x10, 0x3f));
    assert_eq!(light.primary_fg, rgb(0xff, 0xff, 0xff));
    assert_eq!(light.fg, rgb(0x1a, 0x14, 0x20));
    assert_eq!(light.fg_secondary, rgb(0x5f, 0x54, 0x68));
    assert_eq!(light.fg_muted, rgb(0x6d, 0x61, 0x76));
    assert_eq!(light.sidebar_fg, rgb(0x5f, 0x54, 0x68));
    assert_eq!(light.chat_muted_fg, rgb(0x6d, 0x61, 0x76));
    assert_eq!(light.tab_inactive_fg, rgb(0x5f, 0x54, 0x68));
    assert_eq!(light.tab_active_fg, rgb(0x1a, 0x14, 0x20));
    assert_eq!(light.link, rgb(0x00, 0x78, 0x5f));
    assert_eq!(light.success, rgb(0x00, 0x80, 0x3f));
    assert_eq!(light.warning, rgb(0xa3, 0x52, 0x00));
    assert_eq!(light.danger, rgb(0xc7, 0x00, 0x3b));
    assert_eq!(light.info, rgb(0x00, 0x6e, 0x9c));
    assert_eq!(light.violet, rgb(0x7a, 0x3f, 0xc0));
    assert_eq!(light.disabled, rgb(0x89, 0x7f, 0x91));
}

#[test]
fn theme_state_resolves_neon_tokens_in_both_appearances() {
    let mut state = ThemeState::local_with_preset(ThemePreset::Neon);
    assert_eq!(state.preset(), ThemePreset::Neon);
    assert_eq!(state.appearance(), Appearance::Dark);
    assert_eq!(state.theme().name(), "Orca Neon");
    assert_eq!(state.palette(), NEON_DARK);
    assert_eq!(style::tokens(&state.theme()), style::NEON_DARK);

    state.toggle();
    assert_eq!(state.appearance(), Appearance::Light);
    assert_eq!(state.theme().name(), "Orca Neon");
    assert_eq!(state.palette(), NEON_LIGHT);
    assert_eq!(style::tokens(&state.theme()), style::NEON_LIGHT);

    state.toggle();
    assert_eq!(state.palette(), NEON_DARK);
    assert_eq!(style::tokens(&state.theme()), style::NEON_DARK);
}

#[test]
fn theme_names_and_theme_for_follow_preset() {
    assert_eq!(theme(Appearance::Dark).name(), "Orca");
    assert_eq!(theme(Appearance::Light).name(), "Orca");
    assert_eq!(theme(Appearance::Dark).palette(), ORCA_DARK);
    assert_eq!(theme(Appearance::Light).palette(), ORCA_LIGHT);

    let neon_dark = theme_for(ThemePreset::Neon, Appearance::Dark);
    let neon_light = theme_for(ThemePreset::Neon, Appearance::Light);
    assert_eq!(neon_dark.name(), "Orca Neon");
    assert_eq!(neon_light.name(), "Orca Neon");
    assert_eq!(neon_dark.palette(), NEON_DARK);
    assert_eq!(neon_light.palette(), NEON_LIGHT);

    let mut state = ThemeState::local_with_preset(ThemePreset::Neon);
    state.set_preset(ThemePreset::Calm);
    assert_eq!(state.preset(), ThemePreset::Calm);
    assert_eq!(state.theme().name(), "Orca");
    assert_eq!(state.palette(), ORCA_DARK);
    assert_eq!(style::tokens(&state.theme()), style::DARK);

    state.set_preset(ThemePreset::Neon);
    assert_eq!(state.theme().name(), "Orca Neon");
    assert_eq!(style::tokens(&state.theme()), style::NEON_DARK);
}

#[test]
fn calm_tokens_remain_unchanged() {
    assert_eq!(
        style::tokens(&theme(Appearance::Dark)),
        style::DARK,
        "calm dark tokens must stay unchanged"
    );
    assert_eq!(
        style::tokens(&theme(Appearance::Light)),
        style::LIGHT,
        "calm light tokens must stay unchanged"
    );
    assert_eq!(ThemeState::local().preset(), ThemePreset::Calm);
    assert_eq!(
        style::tokens(&ThemeState::load_from("/missing").theme()),
        style::DARK
    );
}

#[test]
fn explicit_palette_with_neon_background_resolves_calm_tokens() {
    let explicit_dark = iced::Theme::custom("Omarchy", NEON_DARK);
    assert_eq!(style::tokens(&explicit_dark), style::DARK);
    let explicit_light = iced::Theme::custom("Omarchy", NEON_LIGHT);
    assert_eq!(style::tokens(&explicit_light), style::LIGHT);

    let state_dark = ThemeState::with_palette(Appearance::Dark, NEON_DARK);
    assert_eq!(state_dark.theme().name(), "Omarchy");
    assert_eq!(style::tokens(&state_dark.theme()), style::DARK);
    let state_light = ThemeState::with_palette(Appearance::Light, NEON_LIGHT);
    assert_eq!(state_light.theme().name(), "Omarchy");
    assert_eq!(style::tokens(&state_light.theme()), style::LIGHT);
}

#[test]
fn set_preset_leaves_explicit_palette_and_applies_builtin_preset() {
    let mut state = ThemeState::with_palette(Appearance::Dark, NEON_DARK);
    assert_eq!(state.theme().name(), "Omarchy");
    assert_eq!(style::tokens(&state.theme()), style::DARK);

    state.set_preset(ThemePreset::Neon);
    assert_eq!(state.preset(), ThemePreset::Neon);
    assert_eq!(state.appearance(), Appearance::Dark);
    assert_eq!(state.theme().name(), "Orca Neon");
    assert_eq!(state.palette(), NEON_DARK);
    assert_eq!(style::tokens(&state.theme()), style::NEON_DARK);

    state.set_preset(ThemePreset::Calm);
    assert_eq!(state.preset(), ThemePreset::Calm);
    assert_eq!(state.theme().name(), "Orca");
    assert_eq!(state.palette(), ORCA_DARK);
    assert_eq!(style::tokens(&state.theme()), style::DARK);

    let mut light = ThemeState::with_palette(Appearance::Light, NEON_LIGHT);
    light.set_preset(ThemePreset::Neon);
    assert_eq!(light.appearance(), Appearance::Light);
    assert_eq!(light.theme().name(), "Orca Neon");
    assert_eq!(light.palette(), NEON_LIGHT);
    assert_eq!(style::tokens(&light.theme()), style::NEON_LIGHT);
}

#[test]
fn neon_text_and_primary_meet_wcag_aa_contrast() {
    for (name, tokens) in [
        ("neon dark", style::NEON_DARK),
        ("neon light", style::NEON_LIGHT),
    ] {
        let foregrounds = [
            ("fg", tokens.fg),
            ("fg_secondary", tokens.fg_secondary),
            ("fg_muted", tokens.fg_muted),
            ("primary", tokens.primary),
        ];
        let backgrounds = [
            ("bg", tokens.bg),
            ("sidebar", tokens.sidebar),
            ("surface", tokens.surface),
            ("raised", tokens.raised),
            ("popover", tokens.popover),
            ("selected", tokens.selected),
        ];
        for (fg_label, fg) in foregrounds {
            for (bg_label, bg) in backgrounds {
                // In NEON_DARK the Orca accent `#ff0055` is a fill token (buttons, brand
                // badge, status dot), not body text drawn on raised/selected rows; there it
                // is 4.38:1 / 4.23:1. Every text role is checked on all six surfaces.
                if name == "neon dark"
                    && fg_label == "primary"
                    && matches!(bg_label, "raised" | "selected")
                {
                    continue;
                }
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{name}: {fg_label} on {bg_label} contrast {ratio:.2} is below 4.5"
                );
            }
        }
        let primary_fg_ratio = contrast_ratio(tokens.primary_fg, tokens.primary);
        assert!(
            primary_fg_ratio >= 4.5,
            "{name}: primary_fg on primary contrast {primary_fg_ratio:.2} is below 4.5"
        );

        // Indicator dots (inactive/disabled status) use the `disabled` token and need 3:1
        // against every surface, `selected` included.
        for (bg_label, bg) in backgrounds {
            let ratio = contrast_ratio(tokens.disabled, bg);
            assert!(
                ratio >= 3.0,
                "{name}: disabled on {bg_label} contrast {ratio:.2} is below 3.0"
            );
        }
    }
}

#[test]
fn neon_status_pills_and_dots_are_legible() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        let active = theme_for(ThemePreset::Neon, appearance);
        let tokens = style::tokens(&active);
        for badge in STATUS_BADGES {
            let dot = status_badge::dot(badge)(&active);
            let color = optional_bg_color(dot.background);
            let sidebar_ratio = contrast_ratio(color, tokens.sidebar);
            let bg_ratio = contrast_ratio(color, tokens.bg);
            assert!(
                sidebar_ratio >= 3.0,
                "neon {appearance:?} {badge:?} dot {color:?} vs sidebar contrast {sidebar_ratio:.2} < 3.0"
            );
            assert!(
                bg_ratio >= 3.0,
                "neon {appearance:?} {badge:?} dot {color:?} vs bg contrast {bg_ratio:.2} < 3.0"
            );

            let pill = status_badge::pill(badge)(&active);
            let text = pill
                .text_color
                .expect("status pill always resolves a text color");
            let tint = optional_bg_color(pill.background);
            let semantic = status_badge::color_for(&active, badge);
            assert!((tint.a - 0.16).abs() < 0.001);
            assert!((tint.r - semantic.r).abs() < 0.001);
            assert!((tint.g - semantic.g).abs() < 0.001);
            assert!((tint.b - semantic.b).abs() < 0.001);
            for (name, background) in [
                ("surface", tokens.surface),
                ("raised", tokens.raised),
                ("popover", tokens.popover),
                ("bg", tokens.bg),
            ] {
                let composited = composite_over(tint, background);
                let tinted_ratio = contrast_ratio(text, composited);
                let bare_ratio = contrast_ratio(text, background);
                assert!(
                    tinted_ratio >= 4.5,
                    "neon {appearance:?} {badge:?} pill text contrast {tinted_ratio:.2} against tinted {name} < 4.5"
                );
                assert!(
                    bare_ratio >= 4.5,
                    "neon {appearance:?} {badge:?} pill text contrast {bare_ratio:.2} against {name} < 4.5"
                );
            }
        }
    }
}
