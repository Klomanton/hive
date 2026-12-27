//! Theme caching and toggling tests (spec §12).

use std::ffi::OsString;
use std::path::Path;
use std::sync::Mutex;

use hive_core::Config;
use hive_ui::app::{App, Message};
use hive_ui::theme::{load_omarchy_palette, Appearance, ThemeState};
use iced::theme::Palette;
use iced::Color;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct HomeGuard {
    previous: Option<OsString>,
}

impl HomeGuard {
    fn set(path: &Path) -> Self {
        let previous = std::env::var_os("HOME");
        std::env::set_var("HOME", path);
        Self { previous }
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
    }
}

#[test]
fn toggling_builtin_theme_changes_appearance_and_palette() {
    let mut state = ThemeState::local();
    assert_eq!(state.appearance(), Appearance::Dark);
    let dark = state.palette();

    state.toggle();
    assert_eq!(state.appearance(), Appearance::Light);
    let light = state.palette();
    assert_ne!(dark, light);

    state.toggle();
    assert_eq!(state.appearance(), Appearance::Dark);
    assert_eq!(state.palette(), dark);
}

#[test]
fn toggling_omarchy_palette_stays_visible_and_toggles_back() {
    let base = Palette {
        background: Color::from_rgb8(0x10, 0x20, 0x30),
        text: Color::from_rgb8(0xd0, 0xe0, 0xf0),
        ..Palette::DARK
    };
    let mut state = ThemeState::with_palette(Appearance::Dark, base);
    assert_eq!(state.palette(), base);

    state.toggle();
    let light = state.palette();
    assert_ne!(light, base);
    assert_eq!(light.background, base.text);
    assert_eq!(light.text, base.background);

    state.toggle();
    assert_eq!(state.palette(), base);
}

#[test]
fn app_toggle_theme_changes_cached_theme() {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    assert_eq!(app.appearance(), Appearance::Dark);
    let before = app.theme().palette();

    let _ = app.update(Message::ToggleTheme);
    assert_eq!(app.appearance(), Appearance::Light);
    let after = app.theme().palette();
    assert_ne!(before, after);
}

#[test]
fn load_from_explicit_palette_path_reads_omarchy_palette_and_falls_back() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing.toml");
    let fallback = ThemeState::load_from(&missing);
    assert_eq!(fallback.appearance(), Appearance::Dark);
    assert_eq!(fallback.palette(), ThemeState::local().palette());
    assert!(load_omarchy_palette(&missing).is_none());

    let colors = dir.path().join("colors.toml");
    std::fs::write(
        &colors,
        "mode = \"light\"\nbackground = \"#102030\"\nforeground = \"#f0e0d0\"\n",
    )
    .expect("write colors.toml");
    assert_eq!(
        load_omarchy_palette(&colors).map(|palette| palette.background),
        Some(Color::from_rgb8(0x10, 0x20, 0x30))
    );
    let state = ThemeState::load_from(&colors);
    assert_eq!(state.appearance(), Appearance::Light);
    assert_eq!(
        state.palette().background,
        Color::from_rgb8(0x10, 0x20, 0x30)
    );
    assert_eq!(state.palette().text, Color::from_rgb8(0xf0, 0xe0, 0xd0));
}

#[test]
fn local_app_does_not_require_home_or_daemon_files() {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let temp = tempfile::tempdir().expect("tempdir");
    let _guard = HomeGuard::set(temp.path());
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let app = App::local(config);
    assert!(app.theme().palette().background != Color::TRANSPARENT);
    assert!(app.status().is_none());
}
