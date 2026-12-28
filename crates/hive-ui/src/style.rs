//! "Calm graphite + Orca accent" design tokens and widget styles for hive-ui.
//!
//! Views call the style functions in this module instead of Iced's built-in
//! `button::primary`/`button::secondary` and `container::bordered_box` classes so the
//! whole application shares one restrained, neutral-graphite look with a single Orca
//! accent (`#ff0055` dark / `#c8103f` light) and the Orca cyan link/focus color. Text
//! hierarchy comes from neutral brightness steps (`fg` -> `fg_secondary` -> `fg_muted`),
//! not from tinting body text. Every style function resolves the active [`Tokens`] from
//! the Iced [`Theme`] via [`tokens`], so toggling the appearance restyles the whole UI.
//! The module only exposes tokens, typography/spacing scales and style callbacks; it does
//! not own any widget state.

use iced::theme::Base;
use iced::widget::{
    button, container, markdown, pane_grid as pane_grid_widget, pick_list as pick_list_widget,
    scrollable as scrollable_widget, text, text_input,
};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector};

// ---------------------------------------------------------------------------
// Theme-aware token sets
// ---------------------------------------------------------------------------

/// Complete set of design tokens for one appearance (dark or light).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub bg: Color,
    pub sidebar: Color,
    pub popover: Color,
    pub surface: Color,
    /// Hover / active-row surface (neutral graphite step above `surface`).
    pub raised: Color,
    /// Background of editable inputs and select fields.
    pub input_bg: Color,
    pub border: Color,
    /// Stronger border for focus and selected/active containers.
    pub border_strong: Color,
    pub sidebar_border: Color,
    pub accent: Color,
    pub selected: Color,
    pub selection: Color,
    pub inline_code_bg: Color,
    pub card_border: Color,
    pub primary: Color,
    pub primary_fg: Color,
    pub fg: Color,
    /// Secondary body text (rows, descriptions).
    pub fg_secondary: Color,
    pub fg_muted: Color,
    pub sidebar_fg: Color,
    pub chat_muted_fg: Color,
    pub tab_inactive_fg: Color,
    pub tab_active_fg: Color,
    pub link: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
    pub violet: Color,
    pub disabled: Color,
}

/// Dark appearance: calm graphite with the Orca accent.
pub const DARK: Tokens = Tokens {
    bg: Color::from_rgb8(0x0b, 0x0c, 0x10),
    sidebar: Color::from_rgb8(0x0f, 0x10, 0x14),
    popover: Color::from_rgb8(0x1a, 0x1d, 0x24),
    surface: Color::from_rgb8(0x16, 0x18, 0x1d),
    raised: Color::from_rgb8(0x1c, 0x1f, 0x26),
    input_bg: Color::from_rgb8(0x0b, 0x0c, 0x10),
    border: Color::from_rgb8(0x24, 0x26, 0x2d),
    border_strong: Color::from_rgb8(0x30, 0x33, 0x3c),
    sidebar_border: Color::from_rgb8(0x24, 0x26, 0x2d),
    accent: Color::from_rgb8(0x1c, 0x1f, 0x26),
    selected: Color::from_rgb8(0x23, 0x26, 0x2f),
    selection: Color::from_rgba8(0xff, 0x00, 0x55, 0.30),
    inline_code_bg: Color::from_rgb8(0x1c, 0x1f, 0x26),
    card_border: Color::from_rgb8(0x24, 0x26, 0x2d),
    primary: Color::from_rgb8(0xff, 0x00, 0x55),
    primary_fg: Color::from_rgb8(0x16, 0x00, 0x0a),
    fg: Color::from_rgb8(0xf5, 0xf6, 0xf8),
    fg_secondary: Color::from_rgb8(0xb8, 0xbc, 0xc7),
    fg_muted: Color::from_rgb8(0x86, 0x8b, 0x99),
    sidebar_fg: Color::from_rgb8(0xb8, 0xbc, 0xc7),
    chat_muted_fg: Color::from_rgb8(0x86, 0x8b, 0x99),
    tab_inactive_fg: Color::from_rgb8(0xb8, 0xbc, 0xc7),
    tab_active_fg: Color::from_rgb8(0xf5, 0xf6, 0xf8),
    link: Color::from_rgb8(0x00, 0xe0, 0xb0),
    success: Color::from_rgb8(0x00, 0xe6, 0x76),
    warning: Color::from_rgb8(0xff, 0xb0, 0x20),
    danger: Color::from_rgb8(0xff, 0x4d, 0x5e),
    info: Color::from_rgb8(0x4d, 0xa3, 0xff),
    violet: Color::from_rgb8(0xa9, 0x7b, 0xff),
    disabled: Color::from_rgb8(0x75, 0x7b, 0x8a),
};

/// Light appearance: white/neutral graphite with a deepened Orca accent.
pub const LIGHT: Tokens = Tokens {
    bg: Color::from_rgb8(0xff, 0xff, 0xff),
    sidebar: Color::from_rgb8(0xf4, 0xf4, 0xf6),
    popover: Color::from_rgb8(0xff, 0xff, 0xff),
    surface: Color::from_rgb8(0xfa, 0xfa, 0xfa),
    raised: Color::from_rgb8(0xf0, 0xf1, 0xf3),
    input_bg: Color::from_rgb8(0xff, 0xff, 0xff),
    border: Color::from_rgb8(0xe5, 0xe7, 0xeb),
    border_strong: Color::from_rgb8(0xc9, 0xcc, 0xd3),
    sidebar_border: Color::from_rgb8(0xe5, 0xe7, 0xeb),
    accent: Color::from_rgb8(0xf0, 0xf1, 0xf3),
    selected: Color::from_rgb8(0xe9, 0xea, 0xee),
    selection: Color::from_rgba8(0xc8, 0x10, 0x3f, 0.18),
    inline_code_bg: Color::from_rgb8(0xf1, 0xf2, 0xf4),
    card_border: Color::from_rgb8(0xe5, 0xe7, 0xeb),
    primary: Color::from_rgb8(0xc8, 0x10, 0x3f),
    primary_fg: Color::from_rgb8(0xff, 0xff, 0xff),
    fg: Color::from_rgb8(0x17, 0x18, 0x1c),
    fg_secondary: Color::from_rgb8(0x5b, 0x60, 0x6d),
    fg_muted: Color::from_rgb8(0x66, 0x6b, 0x78),
    sidebar_fg: Color::from_rgb8(0x5b, 0x60, 0x6d),
    chat_muted_fg: Color::from_rgb8(0x66, 0x6b, 0x78),
    tab_inactive_fg: Color::from_rgb8(0x5b, 0x60, 0x6d),
    tab_active_fg: Color::from_rgb8(0x17, 0x18, 0x1c),
    link: Color::from_rgb8(0x00, 0x78, 0x5f),
    success: Color::from_rgb8(0x00, 0x80, 0x3f),
    warning: Color::from_rgb8(0xa3, 0x52, 0x00),
    danger: Color::from_rgb8(0xc7, 0x00, 0x3b),
    info: Color::from_rgb8(0x00, 0x6e, 0x9c),
    violet: Color::from_rgb8(0x7a, 0x3f, 0xc0),
    disabled: Color::from_rgb8(0x80, 0x85, 0x90),
};

/// "Orca Neon" dark appearance: black-violet surfaces with neon pink/cyan accents.
pub const NEON_DARK: Tokens = Tokens {
    bg: Color::from_rgb8(0x0b, 0x09, 0x10),
    sidebar: Color::from_rgb8(0x12, 0x0e, 0x18),
    popover: Color::from_rgb8(0x1b, 0x15, 0x22),
    surface: Color::from_rgb8(0x16, 0x10, 0x1d),
    raised: Color::from_rgb8(0x22, 0x18, 0x28),
    input_bg: Color::from_rgb8(0x0b, 0x09, 0x10),
    border: Color::from_rgb8(0x2a, 0x1b, 0x2f),
    border_strong: Color::from_rgb8(0x3a, 0x24, 0x40),
    sidebar_border: Color::from_rgb8(0x2a, 0x1b, 0x2f),
    accent: Color::from_rgb8(0x22, 0x18, 0x28),
    selected: Color::from_rgb8(0x27, 0x1a, 0x2e),
    selection: Color::from_rgba8(0xff, 0x00, 0x55, 0.30),
    inline_code_bg: Color::from_rgb8(0x22, 0x18, 0x28),
    card_border: Color::from_rgb8(0x2a, 0x1b, 0x2f),
    primary: Color::from_rgb8(0xff, 0x00, 0x55),
    primary_fg: Color::from_rgb8(0x16, 0x00, 0x0a),
    fg: Color::from_rgb8(0xf2, 0xee, 0xf5),
    fg_secondary: Color::from_rgb8(0xb9, 0xa7, 0xb0),
    // Deviates from the report palette `#7f6b76` so muted text stays at >=4.5:1 on every
    // surface it is drawn on (selected `#271a2e` is the tightest at 4.64:1).
    fg_muted: Color::from_rgb8(0x95, 0x83, 0x8e),
    sidebar_fg: Color::from_rgb8(0xb9, 0xa7, 0xb0),
    chat_muted_fg: Color::from_rgb8(0x95, 0x83, 0x8e),
    tab_inactive_fg: Color::from_rgb8(0xb9, 0xa7, 0xb0),
    tab_active_fg: Color::from_rgb8(0xf2, 0xee, 0xf5),
    link: Color::from_rgb8(0x00, 0xff, 0xc8),
    success: Color::from_rgb8(0x00, 0xe6, 0x76),
    warning: Color::from_rgb8(0xff, 0xb0, 0x20),
    danger: Color::from_rgb8(0xff, 0x4d, 0x5e),
    info: Color::from_rgb8(0x00, 0xc3, 0xff),
    violet: Color::from_rgb8(0xd5, 0x7b, 0xff),
    disabled: Color::from_rgb8(0x7a, 0x6b, 0x75),
};

/// "Orca Neon" light appearance: pale violet-tinted surfaces with deepened neon accents.
pub const NEON_LIGHT: Tokens = Tokens {
    bg: Color::from_rgb8(0xfa, 0xf7, 0xfb),
    sidebar: Color::from_rgb8(0xf3, 0xee, 0xf5),
    popover: Color::from_rgb8(0xff, 0xff, 0xff),
    surface: Color::from_rgb8(0xfd, 0xfb, 0xfe),
    raised: Color::from_rgb8(0xf0, 0xe9, 0xf2),
    input_bg: Color::from_rgb8(0xff, 0xff, 0xff),
    border: Color::from_rgb8(0xe4, 0xd9, 0xe8),
    border_strong: Color::from_rgb8(0xcb, 0xb8, 0xd3),
    sidebar_border: Color::from_rgb8(0xe4, 0xd9, 0xe8),
    accent: Color::from_rgb8(0xf0, 0xe9, 0xf2),
    selected: Color::from_rgb8(0xec, 0xe1, 0xf0),
    selection: Color::from_rgba8(0xc8, 0x10, 0x3f, 0.18),
    inline_code_bg: Color::from_rgb8(0xf1, 0xe9, 0xf4),
    card_border: Color::from_rgb8(0xe4, 0xd9, 0xe8),
    primary: Color::from_rgb8(0xc8, 0x10, 0x3f),
    primary_fg: Color::from_rgb8(0xff, 0xff, 0xff),
    fg: Color::from_rgb8(0x1a, 0x14, 0x20),
    fg_secondary: Color::from_rgb8(0x5f, 0x54, 0x68),
    fg_muted: Color::from_rgb8(0x6d, 0x61, 0x76),
    sidebar_fg: Color::from_rgb8(0x5f, 0x54, 0x68),
    chat_muted_fg: Color::from_rgb8(0x6d, 0x61, 0x76),
    tab_inactive_fg: Color::from_rgb8(0x5f, 0x54, 0x68),
    tab_active_fg: Color::from_rgb8(0x1a, 0x14, 0x20),
    link: Color::from_rgb8(0x00, 0x78, 0x5f),
    success: Color::from_rgb8(0x00, 0x80, 0x3f),
    warning: Color::from_rgb8(0xa3, 0x52, 0x00),
    danger: Color::from_rgb8(0xc7, 0x00, 0x3b),
    info: Color::from_rgb8(0x00, 0x6e, 0x9c),
    violet: Color::from_rgb8(0x7a, 0x3f, 0xc0),
    // Darkened from `#8a8092` so indicator dots stay at >=3:1 on every light surface;
    // `selected` (`#ece1f0`) is the tightest at 3.01:1.
    disabled: Color::from_rgb8(0x89, 0x7f, 0x91),
};

/// True when a token set belongs to a light appearance (calm or Orca Neon).
fn is_light_tokens(tokens: Tokens) -> bool {
    tokens == LIGHT || tokens == NEON_LIGHT
}

/// Resolves the token set for the active Iced theme.
///
/// [`NEON_LIGHT`] / [`NEON_DARK`] are selected only when both the theme name is the
/// built-in `"Orca Neon"` and its background matches the corresponding Neon palette. An
/// explicit Omarchy palette that happens to reuse a Neon-like background still resolves to
/// the calm tokens. Otherwise a palette counts as light when its background is bright
/// (channel sum above 1.5), which covers `ORCA_LIGHT` and explicit light Omarchy palettes;
/// everything else uses [`DARK`].
pub fn tokens(theme: &Theme) -> Tokens {
    let background = theme.palette().background;
    if theme.name() == "Orca Neon" {
        if background == crate::theme::NEON_DARK.background {
            return NEON_DARK;
        }
        if background == crate::theme::NEON_LIGHT.background {
            return NEON_LIGHT;
        }
    }
    if background.r + background.g + background.b > 1.5 {
        LIGHT
    } else {
        DARK
    }
}

// ---------------------------------------------------------------------------
// Backward-compatible dark token constants
// ---------------------------------------------------------------------------

/// Main application / editor background (dark token).
pub const BG: Color = DARK.bg;
/// Sidebar background (dark token).
pub const SIDEBAR: Color = DARK.sidebar;
/// Popover / overlay panel / input surface (dark token).
pub const POPOVER: Color = DARK.popover;
/// Card / raised surface (dark token).
pub const SURFACE: Color = DARK.surface;
/// Default border (dark token).
pub const BORDER: Color = DARK.border;
/// Sidebar border (dark token).
pub const SIDEBAR_BORDER: Color = DARK.sidebar_border;
/// Hover / selected surface accent (dark token).
pub const ACCENT: Color = DARK.accent;
/// Selected session item background (dark token).
pub const SELECTED: Color = DARK.selected;
/// Text selection background (dark token).
pub const SELECTION: Color = DARK.selection;
/// Primary / accent fill (dark token).
pub const PRIMARY: Color = DARK.primary;
/// Foreground on PRIMARY fill (dark token).
pub const PRIMARY_FG: Color = DARK.primary_fg;
/// Primary foreground text (dark token).
pub const FG: Color = DARK.fg;
/// Muted foreground text (dark token).
pub const FG_MUTED: Color = DARK.fg_muted;
/// Sidebar foreground text (dark token).
pub const SIDEBAR_FG: Color = DARK.sidebar_fg;
/// Active tab foreground (dark token).
pub const TAB_ACTIVE_FG: Color = DARK.tab_active_fg;
/// Link and focus ring color (dark token).
pub const LINK: Color = DARK.link;

/// Success / ready (dark token).
pub const SUCCESS: Color = DARK.success;
/// Warning / attention (dark token).
pub const WARNING: Color = DARK.warning;
/// Danger / error (dark token).
pub const DANGER: Color = DARK.danger;
/// Info / neutral accent (dark token).
pub const INFO: Color = DARK.info;
/// Violet accent (dark token).
pub const VIOLET: Color = DARK.violet;
/// Muted / disabled text (dark token).
pub const DISABLED: Color = DARK.disabled;

/// Monospace font for the console, code, and badges.
pub const FONT_MONO: Font = Font::MONOSPACE;

/// Radius of small controls (buttons, inputs, cards).
pub const RADIUS_SMALL: f32 = 6.0;
/// Radius of panels.
pub const RADIUS_PANEL: f32 = 8.0;
/// Radius of dialogs / overlay panels.
pub const RADIUS_DIALOG: f32 = 10.0;
/// Fully rounded pill radius.
pub const RADIUS_PILL: f32 = 999.0;

// ---------------------------------------------------------------------------
// Typography scale
// ---------------------------------------------------------------------------

/// Page title (20 px, semibold): History, Subs, Modules, empty states.
pub const TEXT_PAGE_TITLE: f32 = 20.0;
/// Dialog / section title (16 px, semibold): modals, panels.
pub const TEXT_TITLE: f32 = 16.0;
/// Session header / heading (15 px, semibold).
pub const TEXT_HEADING: f32 = 15.0;
/// Primary body text, buttons and inputs (14 px).
pub const TEXT_BODY: f32 = 14.0;
/// Secondary text: session rows and descriptions (13 px).
pub const TEXT_SECONDARY: f32 = 13.0;
/// Captions, metadata, pills and uppercase section labels (12 px).
pub const TEXT_CAPTION: f32 = 12.0;
/// Minimum size: keyboard chips and fine print (11 px; 10 px is not used).
pub const TEXT_MIN: f32 = 11.0;

// ---------------------------------------------------------------------------
// Spacing scale
// ---------------------------------------------------------------------------

/// Extra-small spacing step (4 px).
pub const SPACE_XS: f32 = 4.0;
/// Small spacing step (8 px).
pub const SPACE_SM: f32 = 8.0;
/// Medium spacing step (12 px).
pub const SPACE_MD: f32 = 12.0;
/// Large spacing step (16 px).
pub const SPACE_LG: f32 = 16.0;
/// Extra-large spacing step (24 px).
pub const SPACE_XL: f32 = 24.0;

fn border(width: f32, color: Color, radius: f32) -> Border {
    Border {
        color,
        width,
        radius: radius.into(),
    }
}

/// Relative luminance of an sRGB color in the `0.0..=1.0` range.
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

/// WCAG relative contrast ratio between two opaque colors.
fn contrast_ratio(a: Color, b: Color) -> f32 {
    let first = luminance(a);
    let second = luminance(b);
    let (lighter, darker) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

/// Composites a translucent `foreground` over an opaque `background`.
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

/// Darkens a translucent pill's text color by 35% so bright accents stay legible on light
/// surfaces. Colors that are already dark enough (relative luminance at or below 0.2) are
/// returned unchanged.
fn pill_text_color(color: Color, light_theme: bool) -> Color {
    if light_theme && luminance(color) > 0.2 {
        Color {
            r: color.r * 0.65,
            g: color.g * 0.65,
            b: color.b * 0.65,
            a: color.a,
        }
    } else {
        color
    }
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// Primary action button: solid primary fill with its on-primary foreground.
pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (background, text_color) = match status {
        button::Status::Active => (Some(t.primary.into()), t.primary_fg),
        button::Status::Hovered => (Some(t.primary.scale_alpha(0.88).into()), t.primary_fg),
        button::Status::Pressed => (Some(t.primary.scale_alpha(0.74).into()), t.primary_fg),
        button::Status::Disabled => (Some(t.surface.into()), t.fg_muted),
    };
    button::Style {
        background,
        text_color,
        border: border(0.0, Color::TRANSPARENT, RADIUS_SMALL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Accent pill button announcing an available hive update in the topbar.
///
/// Uses the primary accent fill with its on-primary foreground and a fully rounded
/// [`RADIUS_PILL`] shape so it stands out from the ghost icon buttons next to it in both
/// appearances.
pub fn update_pill(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (background, text_color) = match status {
        button::Status::Active => (Some(t.primary.into()), t.primary_fg),
        button::Status::Hovered => (Some(t.primary.scale_alpha(0.88).into()), t.primary_fg),
        button::Status::Pressed => (Some(t.primary.scale_alpha(0.74).into()), t.primary_fg),
        button::Status::Disabled => (Some(t.surface.into()), t.fg_muted),
    };
    button::Style {
        background,
        text_color,
        border: border(0.0, Color::TRANSPARENT, RADIUS_PILL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Secondary button: popover surface with a subtle 1px border.
pub fn secondary_button(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (background, text_color) = match status {
        button::Status::Active => (Some(t.popover.into()), t.fg),
        button::Status::Hovered => (Some(t.accent.into()), t.fg),
        button::Status::Pressed => (Some(t.selected.into()), t.fg),
        button::Status::Disabled => (Some(t.popover.into()), t.disabled),
    };
    button::Style {
        background,
        text_color,
        border: border(1.0, t.border, RADIUS_SMALL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Compact text/icon button (toolbar, remove links, close x, details links).
pub fn ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (background, text_color) = match status {
        button::Status::Active => (None, t.fg_muted),
        button::Status::Hovered => (Some(t.accent.into()), t.fg),
        button::Status::Pressed => (Some(t.selected.into()), t.fg),
        button::Status::Disabled => (None, t.disabled),
    };
    button::Style {
        background,
        text_color,
        border: border(0.0, Color::TRANSPARENT, RADIUS_SMALL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Tab button; active tabs get the accent surface and bright foreground.
pub fn tab_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let t = tokens(theme);
        let (background, text_color) = if active {
            match status {
                button::Status::Active => (Some(t.raised.into()), t.tab_active_fg),
                button::Status::Hovered => {
                    (Some(t.raised.scale_alpha(0.85).into()), t.tab_active_fg)
                }
                button::Status::Pressed => (Some(t.selected.into()), t.tab_active_fg),
                button::Status::Disabled => (None, t.disabled),
            }
        } else {
            match status {
                button::Status::Active => (None, t.tab_inactive_fg),
                button::Status::Hovered => (Some(t.accent.into()), t.tab_active_fg),
                button::Status::Pressed => (Some(t.selected.into()), t.tab_active_fg),
                button::Status::Disabled => (None, t.disabled),
            }
        };
        button::Style {
            background,
            text_color,
            border: border(0.0, Color::TRANSPARENT, RADIUS_SMALL),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Sidebar session item; selected rows are highlighted with a border.
///
/// Unselected rows keep a transparent 1px border so selecting a row never shifts the
/// content by one pixel.
pub fn sidebar_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let t = tokens(theme);
        if selected {
            let (background, text_color) = match status {
                button::Status::Active => (Some(t.selected.into()), t.fg),
                button::Status::Hovered => (Some(t.selected.into()), t.fg),
                button::Status::Pressed => (Some(t.accent.into()), t.fg),
                button::Status::Disabled => (Some(t.selected.into()), t.disabled),
            };
            button::Style {
                background,
                text_color,
                border: border(1.0, t.border_strong, RADIUS_SMALL),
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            let (background, text_color) = match status {
                button::Status::Active => (None, t.sidebar_fg),
                button::Status::Hovered => (Some(t.accent.into()), t.fg),
                button::Status::Pressed => (Some(t.selected.into()), t.fg),
                button::Status::Disabled => (None, t.disabled),
            };
            button::Style {
                background,
                text_color,
                border: border(1.0, Color::TRANSPARENT, RADIUS_SMALL),
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

/// Topbar section tab: active tabs use the raised surface with `fg`, inactive tabs use
/// `fg_secondary` and an accent hover surface.
pub fn nav_tab(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let t = tokens(theme);
        let (background, text_color) = if active {
            match status {
                button::Status::Active => (Some(t.raised.into()), t.fg),
                button::Status::Hovered => (Some(t.raised.scale_alpha(0.85).into()), t.fg),
                button::Status::Pressed => (Some(t.selected.into()), t.fg),
                button::Status::Disabled => (None, t.disabled),
            }
        } else {
            match status {
                button::Status::Active => (None, t.fg_secondary),
                button::Status::Hovered => (Some(t.accent.into()), t.fg),
                button::Status::Pressed => (Some(t.selected.into()), t.fg),
                button::Status::Disabled => (None, t.disabled),
            }
        };
        button::Style {
            background,
            text_color,
            border: border(0.0, Color::TRANSPARENT, RADIUS_SMALL),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Sidebar session/group row: active rows sit on the selected surface, inactive rows are
/// transparent with an accent hover surface (no outline).
pub fn sidebar_row(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let t = tokens(theme);
        let (background, text_color) = if active {
            match status {
                button::Status::Active | button::Status::Hovered => (Some(t.selected.into()), t.fg),
                button::Status::Pressed => (Some(t.accent.into()), t.fg),
                button::Status::Disabled => (Some(t.selected.into()), t.disabled),
            }
        } else {
            match status {
                button::Status::Active => (None, t.fg_secondary),
                button::Status::Hovered => (Some(t.accent.into()), t.fg),
                button::Status::Pressed => (Some(t.selected.into()), t.fg),
                button::Status::Disabled => (None, t.disabled),
            }
        };
        button::Style {
            background,
            text_color,
            border: border(0.0, Color::TRANSPARENT, RADIUS_SMALL),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Containers
// ---------------------------------------------------------------------------

/// Main panel surface.
pub fn panel(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg),
        background: Some(t.bg.into()),
        border: border(1.0, t.border, RADIUS_PANEL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Sidebar surface.
pub fn sidebar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.sidebar_fg),
        background: Some(t.sidebar.into()),
        border: border(1.0, t.sidebar_border, 0.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Card / raised surface.
pub fn card(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg),
        background: Some(t.surface.into()),
        border: border(1.0, t.card_border, RADIUS_SMALL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Empty-state card surface: `surface` with a strong 1px border and panel radius so the
/// centered empty-state card reads as a distinct surface in both themes.
pub fn empty_card(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg),
        background: Some(t.surface.into()),
        border: border(1.0, t.border_strong, RADIUS_PANEL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Dialog / overlay panel with a soft shadow.
pub fn overlay_panel(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg),
        background: Some(t.popover.into()),
        border: border(1.0, t.border_strong, RADIUS_DIALOG),
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.45),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        snap: true,
    }
}

/// Full-window scrim behind dialogs.
pub fn scrim(theme: &Theme) -> container::Style {
    let alpha = if is_light_tokens(tokens(theme)) {
        0.32
    } else {
        0.55
    };
    container::Style {
        text_color: None,
        background: Some(Color::from_rgba8(0, 0, 0, alpha).into()),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Toolbar header surface: the application background, with the 1px bottom rule drawn by a
/// separate [`divider`] container (Iced 0.14 borders have no per-side widths).
pub fn header(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg),
        background: Some(t.bg.into()),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// 1px horizontal divider line (toolbar and tab-strip bottom borders).
pub fn divider(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(tokens(theme).border.into()),
        ..container::Style::default()
    }
}

/// Right-hand session context panel surface: sidebar background without borders (the 1 px
/// left rule is a separate vertical [`divider`] strip).
pub fn context_panel(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.sidebar_fg),
        background: Some(t.sidebar.into()),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Bottom status-bar surface: sidebar background without borders (the 1 px top rule is a
/// separate [`divider`] container).
pub fn status_bar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg_muted),
        background: Some(t.sidebar.into()),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Primary accent square behind the topbar brand mark.
pub fn brand_badge(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.primary_fg),
        background: Some(t.primary.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: RADIUS_SMALL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Keyboard keycap chip for status-bar shortcut hints.
pub fn status_chip(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.fg_secondary),
        background: Some(t.raised.into()),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: RADIUS_SMALL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Left accent bar for the active sidebar session row; transparent when inactive so rows do
/// not shift horizontally.
pub fn accent_bar(active: bool) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| {
        let background = if active {
            Some(tokens(theme).primary.into())
        } else {
            None
        };
        container::Style {
            background,
            ..container::Style::default()
        }
    }
}

fn dot_style(color: Color) -> container::Style {
    container::Style {
        text_color: None,
        background: Some(color.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: RADIUS_PILL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Small circular indicator dot in a fixed color (session status dots).
pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style + 'static {
    move |_theme| dot_style(color)
}

/// Theme-aware daemon indicator dot: `success` when connected to `hived`, `disabled` in local
/// mode.
pub fn status_dot(connected: bool) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| {
        let t = tokens(theme);
        let color = if connected { t.success } else { t.disabled };
        dot_style(color)
    }
}

// ---------------------------------------------------------------------------
// Inputs and chrome
// ---------------------------------------------------------------------------

/// Text input style with an accent focus ring.
pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let t = tokens(theme);
    let border_color = match status {
        text_input::Status::Active | text_input::Status::Hovered => t.border,
        text_input::Status::Focused { .. } => t.link,
        text_input::Status::Disabled => t.border,
    };
    let value = match status {
        text_input::Status::Disabled => t.disabled,
        _ => t.fg,
    };
    text_input::Style {
        background: t.input_bg.into(),
        border: border(1.0, border_color, RADIUS_SMALL),
        icon: t.fg_muted,
        placeholder: t.fg_muted,
        value,
        selection: t.selection,
    }
}

/// Pick-list style matching text inputs.
pub fn pick_list(theme: &Theme, status: pick_list_widget::Status) -> pick_list_widget::Style {
    let t = tokens(theme);
    let border_color = match status {
        pick_list_widget::Status::Opened { .. } => t.link,
        pick_list_widget::Status::Active | pick_list_widget::Status::Hovered => t.border,
    };
    pick_list_widget::Style {
        text_color: t.fg,
        placeholder_color: t.fg_muted,
        handle_color: t.fg_muted,
        background: t.popover.into(),
        border: border(1.0, border_color, RADIUS_SMALL),
    }
}

/// Closed searchable-select field styled like the former pick-list control.
pub fn select_field(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (background, text_color) = match status {
        button::Status::Active | button::Status::Hovered => (Some(t.input_bg.into()), t.fg),
        button::Status::Pressed => (Some(t.selection.into()), t.fg),
        button::Status::Disabled => (Some(t.input_bg.into()), t.fg_muted),
    };
    button::Style {
        background,
        text_color,
        border: border(1.0, t.border, RADIUS_SMALL),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Scrollable style: transparent container, thin rail and muted scroller.
pub fn scrollable(theme: &Theme, status: scrollable_widget::Status) -> scrollable_widget::Style {
    let t = tokens(theme);
    let rail = scrollable_widget::Rail {
        background: Some(t.sidebar.into()),
        border: border(0.0, Color::TRANSPARENT, 2.0),
        scroller: scrollable_widget::Scroller {
            background: t.accent.into(),
            border: border(1.0, t.border_strong, 2.0),
        },
    };
    let hovered = scrollable_widget::Rail {
        scroller: scrollable_widget::Scroller {
            background: t.sidebar_fg.into(),
            border: border(1.0, t.border_strong, 2.0),
        },
        ..rail
    };
    let dragged = scrollable_widget::Rail {
        scroller: scrollable_widget::Scroller {
            background: t.link.into(),
            border: border(1.0, t.border_strong, 2.0),
        },
        ..rail
    };

    let (vertical_rail, horizontal_rail) = match status {
        scrollable_widget::Status::Active { .. } => (rail, rail),
        scrollable_widget::Status::Hovered {
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
            ..
        } => (
            if is_vertical_scrollbar_hovered {
                hovered
            } else {
                rail
            },
            if is_horizontal_scrollbar_hovered {
                hovered
            } else {
                rail
            },
        ),
        scrollable_widget::Status::Dragged {
            is_horizontal_scrollbar_dragged,
            is_vertical_scrollbar_dragged,
            ..
        } => (
            if is_vertical_scrollbar_dragged {
                dragged
            } else {
                rail
            },
            if is_horizontal_scrollbar_dragged {
                dragged
            } else {
                rail
            },
        ),
    };

    scrollable_widget::Style {
        container: container::Style::default(),
        vertical_rail,
        horizontal_rail,
        gap: None,
        auto_scroll: scrollable_widget::AutoScroll {
            background: t.bg.into(),
            border: border(1.0, t.border, RADIUS_PILL),
            shadow: Shadow {
                color: Color::from_rgba8(0, 0, 0, 0.45),
                offset: Vector::ZERO,
                blur_radius: 4.0,
            },
            icon: t.fg_muted,
        },
    }
}

/// Pane-grid split lines and hover highlight.
pub fn pane_grid(theme: &Theme) -> pane_grid_widget::Style {
    let t = tokens(theme);
    pane_grid_widget::Style {
        hovered_region: pane_grid_widget::Highlight {
            background: t.accent.scale_alpha(0.25).into(),
            border: border(1.0, t.accent, RADIUS_SMALL),
        },
        picked_split: pane_grid_widget::Line {
            color: t.border,
            width: 1.0,
        },
        hovered_split: pane_grid_widget::Line {
            color: t.link,
            width: 1.0,
        },
    }
}

// ---------------------------------------------------------------------------
// Text styles
// ---------------------------------------------------------------------------

fn text_style(color: Color) -> text::Style {
    text::Style { color: Some(color) }
}

/// Primary body text in the active theme's foreground color.
pub fn text_primary(theme: &Theme) -> text::Style {
    text_style(tokens(theme).fg)
}

/// Text placed on a `primary` fill (brand badge, primary buttons).
pub fn text_on_primary(theme: &Theme) -> text::Style {
    text_style(tokens(theme).primary_fg)
}

/// Secondary body text in the active theme.
pub fn text_secondary(theme: &Theme) -> text::Style {
    text_style(tokens(theme).fg_secondary)
}

/// Muted secondary text in the active theme.
pub fn text_muted(theme: &Theme) -> text::Style {
    text_style(tokens(theme).fg_muted)
}

/// Sidebar text in the active theme.
pub fn text_sidebar(theme: &Theme) -> text::Style {
    text_style(tokens(theme).sidebar_fg)
}

/// Accent text (primary actions, active indicators) in the active theme.
pub fn text_accent(theme: &Theme) -> text::Style {
    text_style(tokens(theme).primary)
}

/// Danger / error text in the active theme.
pub fn text_danger(theme: &Theme) -> text::Style {
    text_style(tokens(theme).danger)
}

/// Warning text in the active theme.
pub fn text_warning(theme: &Theme) -> text::Style {
    text_style(tokens(theme).warning)
}

/// Success text in the active theme.
pub fn text_success(theme: &Theme) -> text::Style {
    text_style(tokens(theme).success)
}

/// Info text in the active theme.
pub fn text_info(theme: &Theme) -> text::Style {
    text_style(tokens(theme).info)
}

/// Disabled / muted-out text in the active theme.
pub fn text_disabled(theme: &Theme) -> text::Style {
    text_style(tokens(theme).disabled)
}

// ---------------------------------------------------------------------------
// Pills / badges and Markdown
// ---------------------------------------------------------------------------

/// Translucent status pill or badge using `color` at 16% alpha and a fully rounded border.
///
/// In the light appearance bright text colors (relative luminance above 0.2, including
/// `DANGER` and `TAB_ACTIVE_FG`) are darkened by 35% so they stay legible on light surfaces;
/// the tint background always keeps the given color.
pub fn pill(color: Color) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| {
        let text_color = pill_text_color(color, is_light_tokens(tokens(theme)));
        container::Style {
            text_color: Some(text_color),
            background: Some(color.scale_alpha(0.16).into()),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: RADIUS_PILL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Alias for [`pill`]; badges share the same translucent pill treatment.
pub fn badge_style(color: Color) -> impl Fn(&Theme) -> container::Style + 'static {
    pill(color)
}

/// True when `text` reaches at least 4.5:1 WCAG contrast against the 16% pill tint
/// composited over every candidate background.
fn pill_contrast_passes(text: Color, tint: Color, backgrounds: &[Color; 4]) -> bool {
    backgrounds
        .iter()
        .all(|background| contrast_ratio(text, composite_over(tint, *background)) >= 4.5)
}

/// Adjusts pill text in small steps until it reaches at least 4.5:1 WCAG contrast against
/// the tinted pill background composited over every candidate surface: light themes darken
/// toward black, dark themes lighten toward white.
fn legible_pill_text(
    color: Color,
    backgrounds: &[Color; 4],
    light_theme: bool,
    steps: usize,
) -> Color {
    let tint = color.scale_alpha(0.16);
    let mut adjusted = pill_text_color(color, light_theme);
    let mut taken = 0;
    while !pill_contrast_passes(adjusted, tint, backgrounds) && taken < steps {
        adjusted = if light_theme {
            Color {
                r: adjusted.r * 0.9,
                g: adjusted.g * 0.9,
                b: adjusted.b * 0.9,
                a: adjusted.a,
            }
        } else {
            Color {
                r: adjusted.r + (1.0 - adjusted.r) * 0.12,
                g: adjusted.g + (1.0 - adjusted.g) * 0.12,
                b: adjusted.b + (1.0 - adjusted.b) * 0.12,
                a: adjusted.a,
            }
        };
        taken += 1;
    }
    adjusted
}

/// Translucent status-badge pill with theme-aware legibility.
///
/// Shares [`pill`]'s 16% tint and rounded corners. The text color is adjusted in small steps
/// until it reaches at least 4.5:1 WCAG contrast against the tinted pill background
/// composited over the worst case of `surface`, `raised`, `popover` and `bg`: light themes
/// darken toward black (starting from [`pill_text_color`]), dark themes lighten toward white.
pub fn status_pill(color: Color) -> impl Fn(&Theme) -> container::Style + 'static {
    move |theme| {
        let t = tokens(theme);
        let backgrounds = [t.surface, t.raised, t.popover, t.bg];
        let text_color = legible_pill_text(color, &backgrounds, is_light_tokens(t), 32);
        container::Style {
            text_color: Some(text_color),
            background: Some(color.scale_alpha(0.16).into()),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: RADIUS_PILL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Markdown rendering settings for text bodies: monospace 13px, themed links and inline code,
/// compact spacing.
pub fn markdown_settings(theme: &Theme) -> markdown::Settings {
    let t = tokens(theme);
    let style = markdown::Style {
        font: FONT_MONO,
        inline_code_highlight: markdown::Highlight {
            background: Background::Color(t.inline_code_bg),
            border: border(0.0, Color::TRANSPARENT, 4.0),
        },
        inline_code_padding: iced::padding::all(2),
        inline_code_color: t.fg,
        inline_code_font: FONT_MONO,
        code_block_font: FONT_MONO,
        link_color: t.link,
    };
    let mut settings = markdown::Settings::with_text_size(13.0, style);
    settings.code_size = 12.0.into();
    settings.spacing = 6.0.into();
    settings
}
