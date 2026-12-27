# hive — план внедрения дизайна GUI (A + B)

Решение владельца (2026-12-27): берём **A + B** — «спокойный графит» (Linear/Geist) как каркас и
типографика + трёхзонный «кокпит» (Conductor/Warp) как раскладка; Orca-акцент `#ff0055` остаётся
единственным основным акцентом, `#00e0b0` — ссылки/фокус. «Orca Neon» — альтернативная тема (U4).

Отчёт и обоснование: `docs/ui-design-research.md`. Мокапы: `docs/ui-design/option-a-calm.png`,
`option-b-cockpit.png`.

Общие правила для всех волн:

- не менять IPC, демон, хранилище, `console.rs` (палитра vt100-терминала `#101116`/`#00a2ff`/`#9dff00`
  остаётся как есть);
- не ослаблять тесты: контраст текста ≥ 4.5:1 в обеих темах, существующие сценарии сохраняются;
- `unwrap`/`expect`/`panic`/`todo!` в `src` не добавлять;
- любой выпадающий список — только через `select.rs` (searchable select);
- анимации — только локальные/`Animation`, без глобального 50-мс тика;
- проверки после каждой волны: `cargo test -p hive-ui`, `cargo fmt --all -- --check`,
  `cargo clippy -p hive-ui --all-targets -- -D warnings`, в конце — `cargo test --workspace`;
- визуальная проверка на DP-1 (`grim -g "1922,28 1916x1050"` после переноса окна на текущий
  workspace) и скриншот до/после.

## U1. Токены, типографика, иконки (S) — сделано, ревью APPROVE (2026-12-27)

Цель: новый `style.rs` (палитра 4.1 и шкала 4.2 из отчёта), `iced_fonts` с Lucide, обновлённые
палитры `theme.rs`, контрастные тесты. Вьюхи и раскладка не меняются — только значения токенов,
новые хелперы и иконки.

Файлы: `crates/hive-ui/Cargo.toml`, `crates/hive-ui/src/style.rs`, `crates/hive-ui/src/theme.rs`,
`crates/hive-ui/src/icons.rs` (новый), `crates/hive-ui/src/lib.rs`, `crates/hive-ui/src/app.rs`
(только `.font(...)` в `run()`), `crates/hive-ui/tests/orca_style.rs`.

Критерии приёмки:

- `Tokens` содержит новые поля `raised`, `border_strong`, `fg_secondary`, `input_bg`; значения
  `DARK`/`LIGHT` совпадают с таблицей 4.1 отчёта; старые публичные алиасы (`BG`, `FG`, `FG_MUTED`,
  `SIDEBAR_FG`, `PRIMARY`, `LINK`, …) сохранены и равны `DARK.*`;
- публичные сигнатуры стиль-функций не изменились, вьюхи собираются без правок;
- `theme.rs`: `ORCA_DARK`/`ORCA_LIGHT` синхронизированы с `DARK`/`LIGHT`
  (`bg`/`text`/`primary`/`success`/`warning`/`danger`), имя темы и API прежние;
- `iced_fonts = { version = "0.3", features = ["lucide"] }`, шрифт зарегистрирован в `app::run`
  (`.font(iced_fonts::LUCIDE_FONT_BYTES)`), `icons.rs` даёт набор иконок Lucide (folder, plus,
  search, settings, history, database, terminal, wallet, moon, sun, x, play, pause, bell,
  alert_triangle, check_circle, loader, git_branch, panel_right) и юнит-тест/смоук, что модуль
  компилируется и иконки создают виджет;
- `tests/orca_style.rs`: обновлены точные значения палитры/токенов, добавлены проверки контраста
  ≥ 4.5:1 для `fg`/`fg_secondary`/`fg_muted`/`accent` на `bg` и `surface` в обеих темах и
  читаемости `pill` в светлой теме; тесты не удалены и не ослаблены;
- `cargo test -p hive-ui`, `cargo test --workspace`, fmt и clippy зелёные; `cargo tree -p hive-ui`
  показывает `iced_fonts`.

## U2. Каркас и навигация (M) — сделано, ревью APPROVE (U2a, U2b)

Цель: топбар с разделами-вкладками и иконками, статус-бар с подсказками, сайдбар с поиском/группами
и строками сессий по шкале 14/13/12, `Ctrl+K` палитра команд (проекты + действия + переходы),
`Ctrl+/` подсказки.

- **U2a** — топбар, сайдбар (поиск, группы, строки), нижний статус-бар, типографика трогаемых вьюх,
  размеры каркаса (`SIDEBAR_WIDTH` 280, `TOOLBAR_HEIGHT` 46, `STATUS_BAR_HEIGHT` 28) и тесты.
- **U2b** — `Ctrl+K` палитра команд (`command_palette.rs` + view), `Ctrl+/` оверлей подсказок,
  клавиатурная навигация, тесты.

Файлы: `crates/hive-ui/src/app.rs`, `views/projects.rs`, `views/session_tabs.rs`,
`views/palette.rs`, `views/command_palette.rs` (новый), `i18n.rs` (en/ru), `views/mod.rs`, `style.rs`
(хелперы для топбара/подсказок), тесты `ui_completeness`, `ui_focus`, `session_tabs_view`,
`projects`, `search_select`.

Критерии приёмки: активный раздел виден; все прежние действия доступны с клавиатуры; новые строки
i18n в обеих локалях; тесты зелёные; `Ctrl+P` сохранён как быстрый переход к проектам.

## U3. Контекст сессии и пустые состояния (M) — сделано, ревью APPROVE (U3a, U3b)

- **U3a** — типографика оставшихся страниц (History, Subs, Modules, Terminal, Settings, select, action_dialog, folder_picker, palette) и компонент `views/empty.rs` + пустые состояния с CTA.
- **U3b** — шапка сессии (50 px), правая панель «Контекст сессии» (312 px, сворачиваемая, автоскрытие < 1100 px), `SESSION_HEADER_HEIGHT`/`CONTEXT_PANEL_WIDTH` в frame math и тестах.

Цель: сворачиваемая правая панель «Контекст сессии» (статус, модель, подписка, идёт, каталог,
действия), шапка сессии 50–54 px с pill и мета, карточки empty-state с CTA для Workspace/History/
Modules/Terminal/Subs, автоскрытие панели на узких окнах (< 1100 px).

Файлы: `crates/hive-ui/src/app.rs`, `views/session_context.rs` (новый), `views/empty.rs` (новый),
`views/{history,subs,modules,terminal,projects,session_tabs,status,status_badge}.rs`, `i18n.rs`,
тесты `gui_smoke`, `app_daemon`, `startup_state`, `history_page`, `modules_page`, `subs_page`,
`terminal_page`, `projects`.

Критерии приёмки: панель скрывается без обрезки на 1100 px; все прежние сообщения/переходы живы;
empty-state содержат понятное действие; тесты зелёные.

## U4. Тема «Orca Neon» и полировка (S) — сделано, ревью APPROVE (2026-12-27)

Цель: палитра D как альтернативная тема (константа/переключатель), финальный визуальный проход,
тени только у модалок/палитры (учитывать `vendor/iced_tiny_skia`), обновить README/CHANGELOG.

Файлы: `style.rs`, `theme.rs`, `i18n.rs`, `README.md`, `CHANGELOG.md`.

Критерии приёмки: обе темы читаемы (контраст-тесты ≥ 4.5:1), полный `cargo test --workspace`,
живой скриншот.


---

## Итог (2026-12-27)

Все волны U1–U4 реализованы и прошли ревью (APPROVE):

- **U1** — токены Calm (`DARK`/`LIGHT`), шкала `TEXT_*`/`SPACE_*`, `iced_fonts` + Lucide (`icons.rs`),
  синхронизированные палитры `ORCA_DARK/ORCA_LIGHT`.
- **U2** — топбар с разделами и иконками, сайдбар 280 px (поиск, группы, карточки-строки сессий),
  нижний статус-бар, `Ctrl+K` палитра команд, `Ctrl+/` подсказки, единый инвариант одного оверлея
  и порядок Esc, контрастные status-pill/dot в обеих темах.
- **U3** — пустые состояния с CTA (`views/empty.rs`) на Workspace/History/Modules/Terminal,
  типографика всех страниц, шапка сессии 50 px с pill/мета, правая панель «Контекст сессии»
  312 px (сворачиваемая, автоскрытие < 1100 px), frame math (`SESSION_HEADER_HEIGHT`,
  `CONTEXT_PANEL_WIDTH`).
- **U4** — пресет темы `ThemePreset { Calm, Neon }` в конфиге (`[general] theme_preset`),
  палитры `NEON_DARK/NEON_LIGHT`, выбор «Theme» в настройках (searchable select), немедленное
  применение и сохранение в `config.toml`, README/CHANGELOG.

Проверки: `cargo test --workspace`, `cargo test -p hive-ui`, `cargo test -p hive-core`,
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` — зелёные.
