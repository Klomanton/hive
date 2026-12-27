//! Runtime UI language switch and translation coverage (spec §12).

use std::collections::HashSet;

use hive_core::Language;
use hive_ui::i18n;

fn has_cyrillic(text: &str) -> bool {
    text.chars()
        .any(|ch| ('\u{0400}'..='\u{04FF}').contains(&ch))
}

/// Strings that are intentionally identical in both languages (brand names, language names and
/// punctuation-only suffixes).
const IDENTICAL_ALLOWLIST: &[&str] = &[
    "app_title",
    "close_tab_button",
    "folder_git_badge",
    "language_english",
    "language_russian",
    "modules_tab_error_suffix",
    "modules_tab_loading_suffix",
    "theme_orca_neon",
];

#[test]
fn language_switch_and_translation_coverage() {
    assert_eq!(i18n::language(), Language::En);
    assert_eq!(i18n::projects_title(), "Projects");
    assert_eq!(i18n::save(), "Save");

    i18n::set_language(Language::Ru);
    assert_eq!(i18n::language(), Language::Ru);
    assert_eq!(i18n::projects_title(), "Проекты");
    assert_eq!(i18n::save(), "Сохранить");
    assert_eq!(i18n::settings_title(), "Настройки");

    // Samples from several message groups differ from English and contain Cyrillic.
    for (english, russian) in [
        ("Running", i18n::status_running()),
        ("Settings", i18n::settings_button()),
        ("Up", i18n::folder_up()),
        ("Add project", i18n::add_project()),
    ] {
        assert_ne!(russian, english, "Russian sample must differ from English");
        assert!(
            has_cyrillic(russian),
            "Russian sample must contain Cyrillic: {russian:?}"
        );
    }
    assert_eq!(i18n::status_running(), "Выполняется");
    assert_eq!(i18n::settings_language_label(), "Язык интерфейса");
    assert_eq!(i18n::folder_up(), "Вверх");

    let mut names = HashSet::new();
    for (name, english, russian) in i18n::ALL_MESSAGES {
        assert!(names.insert(*name), "duplicate message name: {name}");
        assert!(!english.is_empty(), "{name}: English string is empty");
        assert!(!russian.is_empty(), "{name}: Russian string is empty");
        assert!(
            !english.contains('\n') && !russian.contains('\n'),
            "{name}: messages must be single-line"
        );
        if !IDENTICAL_ALLOWLIST.contains(name) {
            assert!(
                has_cyrillic(russian),
                "{name}: Russian translation must contain Cyrillic: {russian:?}"
            );
        }
    }
    assert!(
        i18n::ALL_MESSAGES.len() >= 151,
        "expected all messages in the table, got {}",
        i18n::ALL_MESSAGES.len()
    );

    i18n::set_language(Language::En);
    assert_eq!(i18n::language(), Language::En);
    assert_eq!(i18n::projects_title(), "Projects");
    assert_eq!(i18n::save(), "Save");
}
