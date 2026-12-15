//! Light/dark Iced theme with colors from the current Omarchy theme (spec §12).
//!
//! Omarchy keeps the active theme palette in `current/theme/colors.toml`. We read it once when
//! resolving [`ThemeState`] and fall back to Iced's built-in light or dark theme otherwise;
//! missing or malformed files never panic. Toggling the appearance derives the opposite palette
//! from the resolved one (or the built-in fallbacks), so it always changes the theme.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use iced::theme::Palette;
use iced::{Color, Theme};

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

/// Cached theme resolution: appearance, light/dark palettes and the rendering theme.
///
/// Constructing a `ThemeState` either resolves the Omarchy palette from disk once
/// ([`ThemeState::load`]) or uses local/built-in colors without touching the filesystem
/// ([`ThemeState::local`], [`ThemeState::with_palette`]). [`ThemeState::toggle`] rebuilds the
/// cached theme without reading files.
#[derive(Debug, Clone)]
pub struct ThemeState {
    appearance: Appearance,
    light: Palette,
    dark: Palette,
    omarchy: bool,
    theme: Theme,
}

impl ThemeState {
    /// Resolves the current Omarchy appearance and palette from disk once.
    pub fn load() -> Self {
        match omarchy_colors_path() {
            Some(path) => Self::load_from(path),
            None => Self::local(),
        }
    }

    /// Resolves the cached theme from an explicit `colors.toml` path.
    ///
    /// Missing or unreadable files fall back to the built-in dark theme without panicking.
    pub fn load_from(path: impl AsRef<Path>) -> Self {
        match read_omarchy(path.as_ref()) {
            Some((appearance, palette)) => Self::from_resolved(appearance, palette, true),
            None => Self::local(),
        }
    }

    /// Creates the built-in dark theme without reading any files.
    pub fn local() -> Self {
        Self::from_resolved(Appearance::Dark, Palette::DARK, false)
    }

    /// Creates a cached theme from an already resolved palette.
    pub fn with_palette(appearance: Appearance, palette: Palette) -> Self {
        Self::from_resolved(appearance, palette, true)
    }

    fn from_resolved(appearance: Appearance, base: Palette, omarchy: bool) -> Self {
        let (light, dark) = if omarchy {
            let opposite = opposite_palette(base);
            match appearance {
                Appearance::Light => (base, opposite),
                Appearance::Dark => (opposite, base),
            }
        } else {
            (Palette::LIGHT, Palette::DARK)
        };
        let mut state = Self {
            appearance,
            light,
            dark,
            omarchy,
            theme: Theme::Dark,
        };
        state.rebuild();
        state
    }

    /// Current light or dark appearance.
    pub fn appearance(&self) -> Appearance {
        self.appearance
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
        self.theme = match self.appearance {
            Appearance::Light if self.omarchy => Theme::custom("Omarchy", self.light),
            Appearance::Light => Theme::Light,
            Appearance::Dark if self.omarchy => Theme::custom("Omarchy", self.dark),
            Appearance::Dark => Theme::Dark,
        };
    }
}

/// Returns the appearance of the current Omarchy theme, defaulting to dark.
pub fn current_appearance() -> Appearance {
    load_omarchy().0
}

/// Builds the Iced theme for `appearance`.
///
/// When an Omarchy `colors.toml` is present its palette is used (deriving the opposite
/// appearance when needed); otherwise this is the built-in light or dark Iced theme matching
/// `appearance`.
pub fn theme(appearance: Appearance) -> Theme {
    match load_omarchy() {
        (detected, Some(base)) => {
            let resolved = ThemeState::with_palette(detected, base);
            let palette = match appearance {
                Appearance::Light => resolved.light,
                Appearance::Dark => resolved.dark,
            };
            Theme::custom("Omarchy", palette)
        }
        (_, None) => match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
        },
    }
}

/// Reads the palette from the current Omarchy theme if available.
pub fn omarchy_palette() -> Option<Palette> {
    load_omarchy().1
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
