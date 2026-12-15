//! Light/dark Iced theme with colors from the current Omarchy theme (spec §12).
//!
//! Omarchy keeps the active theme palette in `current/theme/colors.toml`. We read it when it is
//! available and fall back to Iced's built-in light or dark theme otherwise; missing or malformed
//! files never panic.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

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

/// Returns the appearance of the current Omarchy theme, defaulting to dark.
pub fn current_appearance() -> Appearance {
    let Some(path) = colors_path() else {
        return Appearance::Dark;
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Appearance::Dark;
    };
    let values = parse_colors(&text);
    match values.get("mode").map(|mode| mode.to_ascii_lowercase()) {
        Some(mode) if mode == "light" => Appearance::Light,
        _ => Appearance::Dark,
    }
}

/// Builds the Iced theme for `appearance`.
///
/// When an Omarchy `colors.toml` is present its palette is used; otherwise this is the built-in
/// light or dark Iced theme matching `appearance`.
pub fn theme(appearance: Appearance) -> Theme {
    match omarchy_palette() {
        Some(palette) => Theme::custom("Omarchy", palette),
        None => match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
        },
    }
}

/// Reads the palette from the current Omarchy theme if available.
pub fn omarchy_palette() -> Option<Palette> {
    let path = colors_path()?;
    let text = fs::read_to_string(path).ok()?;
    let values = parse_colors(&text);
    let fallback = match current_appearance() {
        Appearance::Light => Palette::LIGHT,
        Appearance::Dark => Palette::DARK,
    };
    Some(Palette {
        background: value_color(&values, "background", fallback.background),
        text: value_color(&values, "foreground", fallback.text),
        primary: value_color(&values, "accent", fallback.primary),
        success: value_color(&values, "green", fallback.success),
        warning: value_color(&values, "yellow", fallback.warning),
        danger: value_color(&values, "red", fallback.danger),
    })
}

fn colors_path() -> Option<PathBuf> {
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
