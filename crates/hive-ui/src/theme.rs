//! Light/dark Iced theme with built-in Orca presets (spec §12).
//!
//! Two built-in presets ship with the app: Calm (`"Orca"`, calm graphite + Orca accent) and
//! [`ThemePreset::Neon`] (`"Orca Neon"`, black-violet surfaces with neon accents), chosen via
//! [`ThemeState::local_with_preset`] / [`ThemeState::set_preset`] / [`theme_for`]. The
//! application's default look is Calm Orca: [`ThemeState::local`] and [`theme`] never touch the
//! filesystem, and [`ThemeState::load`] uses the same Calm Orca palette. Explicit Omarchy
//! `colors.toml` files can still be loaded via [`load_omarchy_palette`], [`ThemeState::load_from`]
//! or [`ThemeState::with_palette`]; missing or malformed files never panic. Toggling the
//! appearance either switches between the preset's light/dark palettes or derives the opposite
//! palette by swapping background and text for explicit palettes.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use hive_core::ThemePreset;
use iced::theme::Palette;
use iced::{Color, Theme};

/// Orca dark palette: calm graphite background with the Orca accent, synced with
/// `style::DARK`.
pub const ORCA_DARK: Palette = Palette {
    background: Color::from_rgb8(0x0b, 0x0c, 0x10),
    text: Color::from_rgb8(0xf5, 0xf6, 0xf8),
    primary: Color::from_rgb8(0xff, 0x00, 0x55),
    success: Color::from_rgb8(0x00, 0xe6, 0x76),
    warning: Color::from_rgb8(0xff, 0xb0, 0x20),
    danger: Color::from_rgb8(0xff, 0x4d, 0x5e),
};

/// Orca light palette: readable dark-on-light variants of the same semantic colors,
/// synced with `style::LIGHT`.
pub const ORCA_LIGHT: Palette = Palette {
    background: Color::from_rgb8(0xff, 0xff, 0xff),
    text: Color::from_rgb8(0x17, 0x18, 0x1c),
    primary: Color::from_rgb8(0xc8, 0x10, 0x3f),
    success: Color::from_rgb8(0x00, 0x80, 0x3f),
    warning: Color::from_rgb8(0xa3, 0x52, 0x00),
    danger: Color::from_rgb8(0xc7, 0x00, 0x3b),
};

/// "Orca Neon" dark palette: black-violet background with neons, synced with
/// `style::NEON_DARK`.
pub const NEON_DARK: Palette = Palette {
    background: Color::from_rgb8(0x0b, 0x09, 0x10),
    text: Color::from_rgb8(0xf2, 0xee, 0xf5),
    primary: Color::from_rgb8(0xff, 0x00, 0x55),
    success: Color::from_rgb8(0x00, 0xe6, 0x76),
    warning: Color::from_rgb8(0xff, 0xb0, 0x20),
    danger: Color::from_rgb8(0xff, 0x4d, 0x5e),
};

/// "Orca Neon" light palette: pale violet-tinted background with deepened neons, synced
/// with `style::NEON_LIGHT`.
pub const NEON_LIGHT: Palette = Palette {
    background: Color::from_rgb8(0xfa, 0xf7, 0xfb),
    text: Color::from_rgb8(0x1a, 0x14, 0x20),
    primary: Color::from_rgb8(0xc8, 0x10, 0x3f),
    success: Color::from_rgb8(0x00, 0x80, 0x3f),
    warning: Color::from_rgb8(0xa3, 0x52, 0x00),
    danger: Color::from_rgb8(0xc7, 0x00, 0x3b),
};

/// Light or dark appearance selected for the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    Light,
    #[default]
    Dark,
}

impl Appearance {
    /// Returns the opposite appearance.
    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Cached theme resolution: appearance, preset, light/dark palettes and the rendering theme.
///
/// Constructing a `ThemeState` either uses the built-in preset palettes without touching the
/// filesystem ([`ThemeState::local`], [`ThemeState::local_with_preset`]) or derives the palette
/// pair from an explicit one ([`ThemeState::load_from`], [`ThemeState::with_palette`]).
/// [`ThemeState::toggle`] and [`ThemeState::set_preset`] rebuild the cached theme without reading
/// files.
#[derive(Debug, Clone)]
pub struct ThemeState {
    appearance: Appearance,
    preset: ThemePreset,
    light: Palette,
    dark: Palette,
    source: ThemeSource,
    theme: Theme,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeSource {
    Orca,
    Explicit,
}

impl ThemeState {
    /// Resolves the default Orca theme without reading the filesystem.
    pub fn load() -> Self {
        Self::local()
    }

    /// Resolves the cached theme from an explicit `colors.toml` path.
    ///
    /// Missing or unreadable files fall back to [`ThemeState::local`] without panicking.
    pub fn load_from(path: impl AsRef<Path>) -> Self {
        match read_omarchy(path.as_ref()) {
            Some((appearance, palette)) => Self::from_resolved(appearance, palette),
            None => Self::local(),
        }
    }

    /// Creates the default calm Orca dark theme without reading any files.
    pub fn local() -> Self {
        Self::local_with_preset(ThemePreset::Calm)
    }

    /// Creates a built-in Orca theme for `preset` without reading any files.
    pub fn local_with_preset(preset: ThemePreset) -> Self {
        let (light, dark) = palettes_for(preset);
        let mut state = Self {
            appearance: Appearance::Dark,
            preset,
            light,
            dark,
            source: ThemeSource::Orca,
            theme: Theme::Dark,
        };
        state.rebuild();
        state
    }

    /// Creates a cached theme from an already resolved palette.
    pub fn with_palette(appearance: Appearance, palette: Palette) -> Self {
        Self::from_resolved(appearance, palette)
    }

    /// Builds a state from an already resolved explicit palette, deriving the opposite
    /// appearance by swapping background and text.
    fn from_resolved(appearance: Appearance, base: Palette) -> Self {
        let opposite = opposite_palette(base);
        let (light, dark) = match appearance {
            Appearance::Light => (base, opposite),
            Appearance::Dark => (opposite, base),
        };
        let mut state = Self {
            appearance,
            preset: ThemePreset::Calm,
            light,
            dark,
            source: ThemeSource::Explicit,
            theme: Theme::Dark,
        };
        state.rebuild();
        state
    }

    /// Current light or dark appearance.
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// Current built-in theme preset.
    pub fn preset(&self) -> ThemePreset {
        self.preset
    }

    /// Switches to the built-in theme preset and rebuilds the cached theme.
    ///
    /// Also leaves any explicit Omarchy palette and returns to the built-in Orca palettes so
    /// the setter always takes effect.
    pub fn set_preset(&mut self, preset: ThemePreset) {
        self.preset = preset;
        self.source = ThemeSource::Orca;
        self.rebuild();
    }

    /// Palette of the currently selected appearance.
    pub fn palette(&self) -> Palette {
        self.theme.palette()
    }

    /// Cached rendering theme.
    pub fn theme(&self) -> Theme {
        self.theme.clone()
    }

    /// Switches between light and dark appearances and rebuilds the cached theme.
    pub fn toggle(&mut self) {
        self.appearance = self.appearance.toggled();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        if self.source == ThemeSource::Orca {
            let (light, dark) = palettes_for(self.preset);
            self.light = light;
            self.dark = dark;
        }
        let palette = match self.appearance {
            Appearance::Light => self.light,
            Appearance::Dark => self.dark,
        };
        let name = match self.source {
            ThemeSource::Orca => match self.preset {
                ThemePreset::Calm => "Orca",
                ThemePreset::Neon => "Orca Neon",
            },
            ThemeSource::Explicit => "Omarchy",
        };
        self.theme = Theme::custom(name, palette);
    }
}

/// Returns the appearance of the current Omarchy theme, defaulting to dark.
pub fn current_appearance() -> Appearance {
    load_omarchy().0
}

/// Built-in palette pair `(light, dark)` for `preset`.
fn palettes_for(preset: ThemePreset) -> (Palette, Palette) {
    match preset {
        ThemePreset::Calm => (ORCA_LIGHT, ORCA_DARK),
        ThemePreset::Neon => (NEON_LIGHT, NEON_DARK),
    }
}

/// Builds the Iced theme for `preset` and `appearance` without reading the filesystem.
pub fn theme_for(preset: ThemePreset, appearance: Appearance) -> Theme {
    let (name, light, dark) = match preset {
        ThemePreset::Calm => ("Orca", ORCA_LIGHT, ORCA_DARK),
        ThemePreset::Neon => ("Orca Neon", NEON_LIGHT, NEON_DARK),
    };
    match appearance {
        Appearance::Light => Theme::custom(name, light),
        Appearance::Dark => Theme::custom(name, dark),
    }
}

/// Builds the calm Orca Iced theme for `appearance` without reading the filesystem.
pub fn theme(appearance: Appearance) -> Theme {
    theme_for(ThemePreset::Calm, appearance)
}

/// Reads a palette from an explicit Omarchy `colors.toml` path.
pub fn load_omarchy_palette(path: impl AsRef<Path>) -> Option<Palette> {
    read_omarchy(path.as_ref()).map(|(_, palette)| palette)
}

fn load_omarchy() -> (Appearance, Option<Palette>) {
    let Some(path) = omarchy_colors_path() else {
        return (Appearance::Dark, None);
    };
    match read_omarchy(&path) {
        Some((appearance, palette)) => (appearance, Some(palette)),
        None => (Appearance::Dark, None),
    }
}

fn read_omarchy(path: &Path) -> Option<(Appearance, Palette)> {
    let text = fs::read_to_string(path).ok()?;
    Some(resolve_colors(&text))
}

fn resolve_colors(text: &str) -> (Appearance, Palette) {
    let values = parse_colors(text);
    let appearance = match values.get("mode").map(|mode| mode.to_ascii_lowercase()) {
        Some(mode) if mode == "light" => Appearance::Light,
        _ => Appearance::Dark,
    };
    let fallback = match appearance {
        Appearance::Light => Palette::LIGHT,
        Appearance::Dark => Palette::DARK,
    };
    let palette = Palette {
        background: value_color(&values, "background", fallback.background),
        text: value_color(&values, "foreground", fallback.text),
        primary: value_color(&values, "accent", fallback.primary),
        success: value_color(&values, "green", fallback.success),
        warning: value_color(&values, "yellow", fallback.warning),
        danger: value_color(&values, "red", fallback.danger),
    };
    (appearance, palette)
}

fn opposite_palette(palette: Palette) -> Palette {
    Palette {
        background: palette.text,
        text: palette.background,
        ..palette
    }
}

/// Resolves the current Omarchy `colors.toml` under XDG state/config or `$HOME`.
///
/// Returns `None` when none of the candidate files exist.
pub fn omarchy_colors_path() -> Option<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut candidates = Vec::new();
    if let Some(state_home) = env::var_os("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        candidates.push(PathBuf::from(state_home).join("omarchy/current/theme/colors.toml"));
    }
    if let Some(config_home) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        candidates.push(PathBuf::from(config_home).join("omarchy/current/theme/colors.toml"));
    }
    if let Some(home) = &home {
        candidates.push(home.join(".local/state/omarchy/current/theme/colors.toml"));
        candidates.push(home.join(".config/omarchy/current/theme/colors.toml"));
        candidates.push(home.join(".local/share/omarchy/current/theme/colors.toml"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn parse_colors(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"').trim_matches('\'').trim();
        if !key.is_empty() && !value.is_empty() {
            values.insert(key, value.to_owned());
        }
    }
    values
}

fn value_color(values: &BTreeMap<String, String>, key: &str, fallback: Color) -> Color {
    values
        .get(key)
        .and_then(|value| parse_color(value))
        .unwrap_or(fallback)
}

fn parse_color(value: &str) -> Option<Color> {
    let hex = value.trim().trim_start_matches('#');
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        3 => {
            let r = hex_nibble(&hex[0..1])?;
            let g = hex_nibble(&hex[1..2])?;
            let b = hex_nibble(&hex[2..3])?;
            Some(Color::from_rgb8(r * 17, g * 17, b * 17))
        }
        6 => {
            let r = hex_pair(&hex[0..2])?;
            let g = hex_pair(&hex[2..4])?;
            let b = hex_pair(&hex[4..6])?;
            Some(Color::from_rgb8(r, g, b))
        }
        8 => {
            let r = hex_pair(&hex[0..2])?;
            let g = hex_pair(&hex[2..4])?;
            let b = hex_pair(&hex[4..6])?;
            let a = hex_pair(&hex[6..8])?;
            Some(Color::from_rgba8(r, g, b, f32::from(a) / 255.0))
        }
        _ => None,
    }
}

fn hex_pair(pair: &str) -> Option<u8> {
    u8::from_str_radix(pair, 16).ok()
}

fn hex_nibble(nibble: &str) -> Option<u8> {
    u8::from_str_radix(nibble, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_malformed_palette_falls_back_without_panicking() {
        let (appearance, palette) = resolve_colors("");
        assert_eq!(appearance, Appearance::Dark);
        assert_eq!(palette, Palette::DARK);

        let (appearance, palette) =
            resolve_colors("# comment\nmode = \"light\"\nbackground = \"not-a-color\"\n");
        assert_eq!(appearance, Appearance::Light);
        assert_eq!(palette, Palette::LIGHT);

        let (_, palette) = resolve_colors("background = #112233\nforeground = #fff\n");
        assert_eq!(palette.background, Color::from_rgb8(0x11, 0x22, 0x33));
        assert_eq!(palette.text, Color::WHITE);
        assert!(parse_color("#zzzzzz").is_none());
    }

    #[test]
    fn toggling_derived_palette_swaps_background_and_text() {
        let base = Palette {
            background: Color::from_rgb8(0x10, 0x20, 0x30),
            text: Color::from_rgb8(0xd0, 0xe0, 0xf0),
            ..Palette::DARK
        };
        let mut state = ThemeState::with_palette(Appearance::Dark, base);
        assert_eq!(state.palette(), base);
        state.toggle();
        assert_eq!(state.appearance(), Appearance::Light);
        let light = state.palette();
        assert_eq!(light.background, base.text);
        assert_eq!(light.text, base.background);
        assert_ne!(light, base);
        state.toggle();
        assert_eq!(state.palette(), base);
    }
}
