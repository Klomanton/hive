//! Localized UI strings (spec §12).
//!
//! Every user-facing string lives here as a function returning the string for the current global
//! interface language. The language defaults to English and can be switched at runtime with
//! [`set_language`]; Russian translations live next to the English originals in the same table.

use std::sync::atomic::{AtomicU8, Ordering};

use hive_core::Language;

const LANGUAGE_EN: u8 = 0;
const LANGUAGE_RU: u8 = 1;

static LANGUAGE: AtomicU8 = AtomicU8::new(LANGUAGE_EN);

/// Returns the current interface language (English by default).
pub fn language() -> Language {
    match LANGUAGE.load(Ordering::Acquire) {
        LANGUAGE_RU => Language::Ru,
        _ => Language::En,
    }
}

/// Sets the global interface language used by all UI string functions.
pub fn set_language(language: Language) {
    let code = match language {
        Language::En => LANGUAGE_EN,
        Language::Ru => LANGUAGE_RU,
    };
    LANGUAGE.store(code, Ordering::Release);
}

fn select(english: &'static str, russian: &'static str) -> &'static str {
    match language() {
        Language::En => english,
        Language::Ru => russian,
    }
}

macro_rules! messages {
    ($(
        $(#[$meta:meta])*
        $name:ident => ($english:literal, $russian:literal);
    )*) => {
        $(
            $(#[$meta])*
            pub fn $name() -> &'static str {
                select($english, $russian)
            }
        )*

        /// All UI messages as `(function name, English, Russian)`, generated from the same table.
        pub const ALL_MESSAGES: &[(&str, &str, &str)] = &[
            $((stringify!($name), $english, $russian)),*
        ];
    };
}

messages! {
    /// Application name shown in the window title.
    app_title => ("hive", "hive");
    /// Left panel header.
    projects_title => ("Projects", "Проекты");
    /// Topbar/toolbar tab that opens the workspace sessions view.
    sessions_button => ("Sessions", "Сессии");
    /// Status bar hint label for the command palette shortcut (Ctrl+K).
    commands_hint => ("Commands", "Команды");
    /// Status bar label when the GUI is connected to `hived`.
    daemon_running => ("hived running", "hived запущен");
    /// Status bar label when the GUI runs locally without `hived`.
    daemon_local => ("local mode", "локальный режим");
    /// Placeholder of the project/session search field in the sidebar.
    search_projects_placeholder => ("Search project…", "Поиск проекта…");
    /// Short label of the new-session action in the sidebar.
    new_session_label => ("New session", "Новая сессия");
    /// Empty-state card shown when the sidebar filter matches nothing.
    sidebar_no_matches => ("No matching projects or sessions.", "Нет подходящих проектов или сессий.");
    /// Button that starts adding a project.
    add_project => ("Add project", "Добавить проект");
    /// Button that confirms adding a project.
    save => ("Save", "Сохранить");
    /// Button that cancels adding a project or closes the active dialog.
    cancel => ("Cancel", "Отмена");
    /// Suffix shown next to a project whose directory is missing.
    project_missing => ("missing", "нет каталога");
    /// Shortcut hint in the project palette/header.
    project_palette => ("Project palette (Ctrl+P)", "Палитра проектов (Ctrl+P)");
    /// Button that creates a new session for the selected project.
    new_session => ("New session (Ctrl+N)", "Новая сессия (Ctrl+N)");
    /// Button that closes the active session tab.
    close_tab => ("Close tab (Ctrl+W)", "Закрыть вкладку (Ctrl+W)");
    /// Button toggling between light and dark themes.
    toggle_theme => ("Toggle theme", "Переключить тему");
    /// Center pane placeholder until a session is opened.
    session_placeholder => ("No session selected", "Сессия не выбрана");
    /// Empty state: no projects discovered in configured roots.
    empty_no_projects => ("No projects yet. Add a project folder to get started.", "Проектов пока нет. Добавьте папку проекта, чтобы начать.");
    /// Empty state: a project has no sessions.
    empty_no_sessions => ("Select a project and start a new session.", "Выберите проект и создайте новую сессию.");
    /// Empty state: pi binary was not found.
    empty_no_pi => ("pi was not found. Install pi or check the binary path in settings.", "pi не найден. Установите pi или проверьте путь к бинарнику в настройках.");
    /// Empty state: no tracker modules are enabled.
    empty_no_modules => ("No tracker modules are enabled.", "Модули трекеров не включены.");
    /// Hint shown in the workspace when a session console is not attached.
    console_disconnected => ("Console is not attached to the daemon.", "Консоль не подключена к демону.");
    /// Label for the model selector.
    model_label => ("Model", "Модель");
    /// Default title prefix for newly opened session tabs.
    session_default_title => ("Session", "Сессия");
    /// Short close control on a session tab.
    close_tab_button => ("×", "×");
    /// Confirmation prompt before closing a running session.
    close_confirmation => ("This session is running. Close it anyway?", "Сессия ещё выполняется. Всё равно закрыть?");
    /// Button that confirms closing a running session.
    close_confirm => ("Close anyway", "Всё равно закрыть");
    /// Status badge label: session created, not started.
    status_created => ("Created", "Создана");
    /// Status badge label: waiting for the concurrency limit.
    status_queued => ("Queued", "В очереди");
    /// Status badge label: process started, first running state not confirmed yet.
    status_starting => ("Starting", "Запуск");
    /// Status badge label: process alive, no run in progress.
    status_idle => ("Idle", "Ожидание");
    /// Status badge label: a run is in progress.
    status_running => ("Running", "Выполняется");
    /// Status badge label: waiting for the user's answer.
    status_waiting_user => ("Waiting", "Ждёт ответа");
    /// Status badge label: context compaction in progress.
    status_compacting => ("Compacting", "Сжатие контекста");
    /// Status badge label: run finished successfully.
    status_done => ("Done", "Готово");
    /// Status badge label: provider error or failed run.
    status_error => ("Error", "Ошибка");
    /// Status badge label: stopped by the user.
    status_stopped => ("Stopped", "Остановлена");
    /// Status badge label: process gone after daemon restart.
    status_interrupted => ("Interrupted", "Прервана");
    /// Counts summary label: running sessions.
    counts_running => ("running", "выполняется");
    /// Counts summary label: sessions waiting for the user.
    counts_waiting => ("waiting", "ожидают");
    /// Counts summary label: sessions in error.
    counts_error => ("error", "ошибок");
    /// Counts summary label: queued sessions.
    counts_queued => ("queued", "в очереди");
    /// Status line shown while `hived` is not reachable and the GUI runs locally.
    daemon_unavailable => ("Daemon is not running — working locally", "Демон не запущен — работаем локально");
    /// Prefix for a daemon request error shown in the status line.
    request_failed => ("Daemon request failed", "Запрос к демону не удался");
    /// Toolbar/page title for the session history page.
    history_title => ("History", "История");
    /// Toolbar button that opens the history page.
    history_button => ("History", "История");
    /// Button that returns from history to the workspace.
    history_back => ("Back to workspace", "Назад к рабочему пространству");
    /// Placeholder for the history search input.
    history_search_placeholder => ("Search sessions", "Поиск сессий");
    /// Placeholder of the history project filter.
    history_all_projects => ("All projects", "Все проекты");
    /// Placeholder of the history state filter.
    history_all_states => ("All states", "Все состояния");
    /// Button that clears history search and filters.
    history_clear_filters => ("Clear filters", "Сбросить фильтры");
    /// Button that resumes/opens one history entry.
    history_open_entry => ("Open", "Открыть");
    /// Label for the preset field of a history entry.
    history_preset_label => ("Preset", "Пресет");
    /// Empty state: no sessions match the history filters.
    history_empty => ("No sessions match your filters.", "Нет сессий, подходящих под фильтры.");
    /// Title of the history empty-state card.
    empty_history_title => ("No sessions found", "Сессий не найдено");
    /// Toggle/line label shown next to an error status for the detailed error text.
    details => ("Details", "Подробности");
    /// Toolbar button that opens the subscriptions page.
    subs_button => ("Subscriptions", "Подписки");
    /// Toolbar/page title for the subscriptions page.
    subs_title => ("Subscriptions", "Подписки");
    /// Button that returns from subscriptions to the workspace.
    subs_back => ("Back to workspace", "Назад к рабочему пространству");
    /// Toolbar button that forces fresh provider auth checks in the background.
    subs_refresh => ("Refresh", "Обновить");
    /// Small indicator shown while a background subscriptions request is in flight.
    subs_refreshing => ("Refreshing…", "Обновление…");
    /// Label of the active subscription row.
    subs_active => ("Active", "Активная");
    /// Label of the fallback subscription row.
    subs_fallback => ("Fallback", "Резервная");
    /// Label of the last-check timestamp row.
    subs_checked_at => ("Last checked", "Последняя проверка");
    /// Placeholder shown when a subscription value, readiness or timestamp is unknown.
    subs_unknown => ("unknown", "неизвестно");
    /// Heading of the provider readiness list.
    subs_readiness => ("Provider readiness", "Готовность провайдеров");
    /// Shown when no provider readiness entries are available.
    subs_no_providers => ("No provider readiness information", "Нет данных о готовности провайдеров");
    /// Red badge text shown when the active subscription needs attention (UC-10).
    subs_active_warning => ("Active subscription needs attention", "Активная подписка требует внимания");
    /// Toolbar button that opens the source-module page.
    modules_button => ("Sources", "Источники");
    /// Toolbar/page title for the source-module page.
    modules_title => ("Sources", "Источники");
    /// Button that returns from the source-module page to the workspace.
    modules_back => ("Back to workspace", "Назад к рабочему пространству");
    /// Toolbar button that refreshes the module list and item cache.
    modules_refresh => ("Refresh", "Обновить");
    /// Placeholder for the module item query filter (title or id).
    modules_query_placeholder => ("Filter by title or id", "Фильтр по названию или id");
    /// Placeholder for the module item state filter.
    modules_state_placeholder => ("Filter by state", "Фильтр по состоянию");
    /// Placeholder for the module item label filter.
    modules_label_placeholder => ("Filter by label", "Фильтр по метке");
    /// Button that clears all module tab filters.
    modules_clear_filters => ("Clear filters", "Сбросить фильтры");
    /// Per-item button that opens the item detail panel.
    modules_details_button => ("Details", "Подробности");
    /// Per-item button that starts an agent session with the item context.
    modules_run_agent => ("Run agent", "Запустить агента");
    /// Per-item button that opens the source system link.
    modules_open_link => ("Open link", "Открыть ссылку");
    /// Marker shown on an item belonging to a truncated group.
    modules_truncated => ("truncated", "обрезано");
    /// Banner shown when the current module fetch was truncated.
    modules_truncated_banner => ("Some groups were truncated by the source limit.", "Некоторые группы обрезаны из-за лимита источника.");
    /// Empty state when the daemon reports no registered modules.
    modules_empty => ("No tracker modules are enabled.", "Модули трекеров не включены.");
    /// Title of the source-modules empty-state card.
    empty_modules_title => ("No sources connected", "Источники не подключены");
    /// Heading of the selected item detail panel.
    modules_detail_title => ("Item details", "Подробности элемента");
    /// One-line status when the run-agent action is used without an active project.
    modules_no_active_project => ("No active project — select a project before running an agent.", "Нет активного проекта — выберите проект перед запуском агента.");
    /// One-line status after selecting an action button (execution is handled by T74).
    modules_action_selected => ("Selected module action", "Выбрано действие модуля");
    /// One-line status when the run-agent action is pressed for an item no longer loaded.
    modules_item_not_loaded => ("Module item is not loaded anymore.", "Элемент модуля больше не загружен.");
    /// Suffix appended to a module tab label whose last fetch failed.
    modules_tab_error_suffix => (" !", " !");
    /// Suffix appended to a module tab label for a module disabled in configuration.
    modules_tab_disabled_suffix => (" (disabled)", " (отключён)");
    /// Suffix appended to a module tab label while its items are loading.
    modules_tab_loading_suffix => (" …", " …");
    /// Explanatory text shown inside a module tab while its items are loading.
    modules_loading => ("Loading items…", "Загрузка элементов…");
    /// Explanatory text shown inside a module tab for a disabled module.
    modules_disabled => ("Module is disabled.", "Модуль отключён.");
    /// Prefix of the explanatory text shown inside a module tab whose fetch failed.
    modules_failed_prefix => ("Module failed", "Сбой модуля");
    /// Explanatory text shown inside a ready module tab that has no items at all.
    modules_no_items => ("No items available in this module.", "В этом модуле нет элементов.");
    /// Explanatory text shown inside a module tab when filters hide every item.
    modules_no_match => ("No items match the current filters.", "Нет элементов, подходящих под текущие фильтры.");
    /// Prefix of the error shown on a module tab when the fetch thread cannot be spawned.
    modules_request_spawn_failed => ("Cannot start module request", "Не удалось запустить запрос модуля");
    /// Prefix of the error shown on a module tab when the `modules.items` payload is malformed.
    modules_invalid_items_response => ("Invalid modules.items response", "Некорректный ответ modules.items");
    /// Fallback error reason shown on a module tab for stale cached data without a daemon reason.
    modules_stale_fallback => ("stale cached data", "устаревшие данные из кэша");
    /// Title of an action confirmation dialog without an action label.
    action_dialog_title => ("Confirm action", "Подтверждение действия");
    /// Heading above the action form fields.
    action_dialog_fields => ("Fields", "Поля");
    /// Marker appended to a required action field label.
    action_dialog_required => ("required", "обязательно");
    /// Shown when an action declares no input fields.
    action_dialog_no_fields => ("This action has no fields.", "У этого действия нет полей.");
    /// Placeholder of an action text field.
    action_dialog_text_placeholder => ("Enter text", "Введите текст");
    /// Placeholder of an action duration field.
    action_dialog_duration_placeholder => ("Duration, e.g. 45m or 1h30m", "Длительность, например 45m или 1h30m");
    /// Shown for a select field in read-only states when no option is selected.
    action_dialog_no_selection => ("No option selected", "Вариант не выбран");
    /// Shown for an empty field in read-only dialog states.
    action_dialog_no_value => ("Not set", "Не задано");
    /// Heading of the payload preview shown after a dry-run.
    action_dialog_payload_preview => ("Payload preview", "Предпросмотр запроса");
    /// Error shown when the action payload preview cannot be built.
    action_dialog_invalid_payload => ("Invalid payload", "Некорректные данные запроса");
    /// Button that requests a dry-run preview of the action.
    action_dialog_preview => ("Preview", "Предпросмотр");
    /// Button that confirms a previewed action.
    action_dialog_confirm => ("Confirm", "Подтвердить");
    /// Button that cancels an action dialog without performing the action.
    action_dialog_cancel => ("Cancel", "Отмена");
    /// Button that closes a terminal action dialog.
    action_dialog_close => ("Close", "Закрыть");
    /// Shown while the confirmed action is being submitted to the daemon.
    action_dialog_submitting => ("Submitting…", "Отправка…");
    /// State label for a completed action.
    action_dialog_done => ("Done", "Готово");
    /// State label for a failed action.
    action_dialog_failed => ("Failed", "Ошибка");
    /// State label for a cancelled action.
    action_dialog_cancelled => ("Cancelled", "Отменено");
    /// Error when an action field id is unknown.
    action_dialog_unknown_field => ("Unknown field", "Неизвестное поле");
    /// Error when text is entered into a non-text action field.
    action_dialog_not_text_field => ("Field does not accept text", "Поле не принимает текст");
    /// Error when selecting an option on a non-select action field.
    action_dialog_not_select_field => ("Field is not a select field", "Поле не является списком выбора");
    /// Error when a select option index is outside the declared options.
    action_dialog_option_out_of_range => ("Option index is out of range", "Индекс варианта вне допустимого диапазона");
    /// Error when a required action field is empty or a selected option disappeared.
    action_dialog_field_required => ("Field is required", "Поле обязательно");
    /// Error when a duration value does not use the supported minutes/hours syntax.
    action_dialog_invalid_duration => ("Invalid duration (use minutes like 45 or 90m, or hours like 1h30m)", "Неверная длительность (укажите минуты, например 45 или 90m, или часы, например 1h30m)");
    /// Error when a selected option index is not present in the field options.
    action_dialog_invalid_selection => ("Selected option is not available", "Выбранный вариант недоступен");
    /// Message returned when the host queued a rate-limited action.
    action_dialog_queued => ("Action queued", "Действие поставлено в очередь");
    /// Error reason when the host skipped a cancelled/queued action.
    action_dialog_skipped => ("Action was skipped", "Действие пропущено");
    /// Fallback failure reason when the host reports a failed action without details.
    action_dialog_action_failed => ("Action failed", "Действие не выполнено");
    /// Error when the daemon returns a malformed action result payload.
    action_dialog_invalid_result => ("Invalid module action result", "Некорректный результат действия модуля");
    /// Error when the daemon reports success without a result object.
    action_dialog_missing_result => ("Module action returned no result", "Действие модуля не вернуло результат");
    /// Status when the selected action spec is no longer available on the item.
    action_dialog_action_not_found => ("Selected action is not available", "Выбранное действие недоступно");
    /// Toolbar button that opens the terminal page.
    terminal_button => ("Terminal", "Терминал");
    /// Toolbar/page title for the terminal page.
    terminal_title => ("Terminal", "Терминал");
    /// Button that returns from the terminal page to the workspace.
    terminal_back => ("Back to workspace", "Назад к рабочему пространству");
    /// Button that opens a new terminal tab in the active project.
    terminal_open => ("Open terminal", "Открыть терминал");
    /// Button that closes a terminal tab.
    terminal_close => ("Close", "Закрыть");
    /// Placeholder for the terminal command input.
    terminal_input_placeholder => ("Type a command…", "Введите команду…");
    /// Button that submits the terminal command input.
    terminal_send => ("Run", "Выполнить");
    /// Empty state when no terminal tab is open.
    terminal_empty => ("No terminal tab is open. Open a terminal in the active project.", "Нет открытых вкладок терминала. Откройте терминал в активном проекте.");
    /// Title of the terminal empty-state card.
    empty_terminal_title => ("No terminal open", "Терминал не открыт");
    /// One-line status when opening a terminal without an active project.
    terminal_no_active_project => ("No active project — select a project before opening a terminal.", "Нет активного проекта — выберите проект перед открытием терминала.");
    /// Shown inside a terminal tab when its shell pane could not be started.
    terminal_pane_unavailable => ("Terminal pane is not available.", "Терминал недоступен.");
    /// Prefix for an error shown when sending input to the terminal fails.
    terminal_input_failed => ("Terminal input failed", "Не удалось отправить ввод в терминал");
    /// Status line when `wl-paste` is not installed or cannot be spawned.
    clipboard_unavailable => ("Clipboard is unavailable: wl-paste is not installed", "Буфер обмена недоступен: не установлен wl-paste");
    /// Status line when reading the clipboard timed out.
    clipboard_timeout => ("Could not read the clipboard: timeout", "Не удалось прочитать буфер обмена: превышено время ожидания");
    /// Status line when reading the clipboard failed for another reason.
    clipboard_failed => ("Could not read the clipboard", "Не удалось прочитать буфер обмена");
    /// Status line when `wl-copy` is not installed or cannot be spawned.
    clipboard_write_unavailable => ("Could not copy to the clipboard: wl-copy is not installed", "Не удалось скопировать в буфер обмена: не установлен wl-copy");
    /// Status line when writing the clipboard timed out.
    clipboard_write_timeout => ("Could not copy to the clipboard: timeout", "Не удалось скопировать в буфер обмена: превышено время ожидания");
    /// Status line when writing the clipboard failed for another reason.
    clipboard_write_failed => ("Could not copy to the clipboard", "Не удалось скопировать в буфер обмена");
    /// Button that navigates to the parent folder in the folder picker.
    folder_up => ("Up", "Вверх");
    /// Empty state when the current folder has no subfolders.
    folder_empty => ("No subfolders", "Нет подпапок");
    /// Button that adds the current folder as a project.
    folder_add_current => ("Add this folder", "Добавить эту папку");
    /// Placeholder for the folder picker path field.
    folder_path_placeholder => ("Folder path", "Путь к папке");
    /// Suffix shown next to a subfolder that is a git repository.
    folder_git_badge => ("git", "git");
    /// Error shown when the chosen path is not a directory.
    folder_not_directory => ("Not a folder", "Не папка");
    /// Error shown when a folder cannot be read.
    folder_read_failed => ("Cannot read folder", "Не удалось прочитать папку");
    /// Toolbar button that opens the settings window.
    settings_button => ("Settings", "Настройки");
    /// Title of the settings window.
    settings_title => ("Settings", "Настройки");
    /// Label of the interface language selector.
    settings_language_label => ("Interface language", "Язык интерфейса");
    /// Label of the theme preset selector.
    settings_theme_label => ("Theme", "Тема");
    /// Theme preset option: calm graphite Orca theme.
    theme_calm => ("Calm", "Спокойная");
    /// Theme preset option: neon Orca theme.
    theme_orca_neon => ("Orca Neon", "Orca Neon");
    /// Label of the default model field.
    settings_model_label => ("Default model", "Модель по умолчанию");
    /// Placeholder of the default model field.
    settings_model_placeholder => ("provider/model", "провайдер/модель");
    /// Label of the default preset field.
    settings_preset_label => ("Default preset", "Пресет по умолчанию");
    /// Placeholder of the default preset field.
    settings_preset_placeholder => ("planner (optional)", "planner (необязательно)");
    /// Preset dropdown option meaning "no preset".
    settings_preset_none => ("No preset", "Без пресета");
    /// Validation error shown when the default model field is empty.
    settings_model_required => ("Default model must not be empty", "Модель по умолчанию не может быть пустой");
    /// Hint shown below the default model and preset fields.
    settings_new_sessions_hint => ("Used for new sessions", "Используется для новых сессий");
    /// Label of the concurrent session limit field.
    settings_concurrency_label => ("Concurrent sessions", "Одновременных сессий");
    /// Placeholder of the concurrent session limit field.
    settings_concurrency_placeholder => ("e.g. 3", "напр. 3");
    /// Hint shown below the concurrent session limit field.
    settings_concurrency_hint => ("Maximum sessions running at once; extra sessions wait in the queue (queued). Applies immediately, including sessions already queued.", "Максимум одновременно работающих сессий; остальные ждут в очереди (queued). Применяется сразу, в том числе к сессиям в очереди.");
    /// Validation error shown when the concurrent session limit is invalid.
    settings_concurrency_invalid => ("Concurrent sessions must be a whole number of at least 1", "Число одновременных сессий должно быть целым числом не меньше 1");
    /// Error shown when saving settings fails.
    settings_write_failed => ("Cannot save settings", "Не удалось сохранить настройки");
    /// Error shown when the daemon rejects applying settings.
    settings_apply_failed => ("Cannot apply settings to the daemon", "Не удалось применить настройки в демоне");
    /// Option label for English in the language selector.
    language_english => ("English", "English");
    /// Option label for Russian in the language selector.
    language_russian => ("Русский", "Русский");
    /// Placeholder of the search input in a searchable select overlay.
    select_search_placeholder => ("Search…", "Поиск…");
    /// Shown in a searchable select overlay when no option matches the query.
    select_no_matches => ("No matches", "Ничего не найдено");
    /// Title of the searchable history project filter overlay.
    history_project_filter_title => ("Filter by project", "Фильтр по проекту");
    /// Title of the searchable history state filter overlay.
    history_state_filter_title => ("Filter by state", "Фильтр по состоянию");
    /// Title of the Ctrl+K command palette.
    command_palette_title => ("Command palette", "Палитра команд");
    /// Placeholder of the Ctrl+K command palette search input.
    command_palette_placeholder => ("Search commands, projects, sessions…", "Поиск команд, проектов, сессий…");
    /// Empty state shown when no command, project or session matches the palette query.
    command_palette_no_matches => ("No matches", "Ничего не найдено");
    /// Command palette action: start a new session.
    command_new_session => ("New session", "Новая сессия");
    /// Command palette action: open the history page.
    command_open_history => ("Open history", "Открыть историю");
    /// Command palette action: open the subscriptions page.
    command_open_subs => ("Subscriptions", "Подписки");
    /// Command palette action: open the sources/modules page.
    command_open_modules => ("Sources", "Источники");
    /// Command palette action: open the terminal page.
    command_open_terminal => ("Terminal", "Терминал");
    /// Command palette action: open the settings overlay.
    command_open_settings => ("Settings", "Настройки");
    /// Command palette action: toggle the light/dark theme.
    command_toggle_theme => ("Toggle theme", "Переключить тему");
    /// Command palette action: open the keyboard shortcuts help overlay.
    command_show_shortcuts => ("Keyboard shortcuts", "Горячие клавиши");
    /// Command palette action: open the project palette.
    command_open_project_palette => ("Project palette", "Палитра проектов");
    /// Title of the keyboard shortcuts help overlay.
    shortcuts_title => ("Keyboard shortcuts", "Горячие клавиши");
    /// Shortcuts help row: create a new session.
    shortcuts_new_session => ("Start a new session", "Создать новую сессию");
    /// Shortcuts help row: open the project palette.
    shortcuts_project_palette => ("Open the project palette", "Открыть палитру проектов");
    /// Shortcuts help row: open the command palette.
    shortcuts_command_palette => ("Open the command palette", "Открыть палитру команд");
    /// Shortcuts help row: switch to the next tab.
    shortcuts_next_tab => ("Switch to the next tab", "Перейти к следующей вкладке");
    /// Shortcuts help row: close the active tab.
    shortcuts_close_tab => ("Close the active tab", "Закрыть активную вкладку");
    /// Shortcuts help row: show keyboard shortcuts.
    shortcuts_shortcuts => ("Show keyboard shortcuts", "Показать горячие клавиши");
    /// Shortcuts help row: close the active dialog/overlay.
    shortcuts_close_dialog => ("Close the active dialog", "Закрыть активное окно");
    /// Shortcuts help row: scroll the console history.
    shortcuts_scroll_console => ("Scroll the console history", "Прокрутить историю консоли");
    /// Shortcuts help row: paste text or an image from the clipboard.
    shortcuts_paste => ("Paste text or an image from the clipboard", "Вставить текст или изображение из буфера");
    /// Footer hint of the keyboard shortcuts help overlay.
    shortcuts_footer => ("Press Esc to close", "Нажмите Esc, чтобы закрыть");
    /// Inline word used in the session header meta line before the preset name.
    session_header_meta_preset => ("preset", "пресет");
    /// Heading of the session context panel.
    context_session_title => ("Session context", "Контекст сессии");
    /// Context panel row label: session status badge.
    context_status_label => ("Status", "Статус");
    /// Context panel row label: default model.
    context_model_label => ("Model", "Модель");
    /// Context panel row label: default preset.
    context_preset_label => ("Preset", "Пресет");
    /// Context panel row label: session identifier.
    context_session_id_label => ("Session ID", "ID сессии");
    /// Context panel row label: project directory.
    context_directory_label => ("Directory", "Каталог");
    /// Context panel row label: console attachment state.
    context_console_label => ("Console", "Консоль");
    /// Context panel console value: console is attached and alive.
    context_console_connected => ("Connected", "Подключена");
    /// Context panel console value: console is missing, detached or exited.
    context_console_disconnected => ("Disconnected", "Не подключена");
    /// Context panel row label: active subscription.
    context_subscription_label => ("Subscription", "Подписка");
    /// Heading of the context panel actions section.
    context_actions_title => ("Actions", "Действия");
    /// Context panel action: start a new session.
    context_action_new_session => ("New session", "Новая сессия");
    /// Context panel action: open the terminal page.
    context_action_terminal => ("Open terminal", "Открыть терминал");
    /// Context panel action: open the history page.
    context_action_history => ("History", "История");
    /// Context panel action: close the active session.
    context_action_close_session => ("Close session", "Закрыть сессию");
    /// Placeholder shown when a model, preset or other optional value is empty.
    context_not_set => ("Not set", "Не задано");
    /// Topbar pill label announcing an available update.
    update_chip_template => ("Update {latest}", "Обновление {latest}");
    /// Title of the update dialog.
    update_dialog_title => ("Update available", "Доступно обновление");
    /// Update dialog body naming the available and installed versions.
    update_dialog_body_template => ("hive {latest} is available (you have {current}).", "Доступна версия hive {latest} (у вас {current}).");
    /// Update dialog primary button that downloads and installs the update.
    update_install_button => ("Update now", "Обновить сейчас");
    /// Update progress while the release is being downloaded and verified.
    update_installing_downloading => ("Downloading and verifying…", "Скачивание и проверка…");
    /// Update progress while files are being installed into the user prefix.
    update_installing_files => ("Installing files…", "Установка файлов…");
    /// Update progress while the daemon is being restarted.
    update_installing_restarting => ("Restarting hived…", "Перезапуск hived…");
    /// Update dialog body after the release has been installed.
    update_installed_body_template => ("hive {latest} is installed. Restart Hive to use the new version.", "hive {latest} установлена. Перезапустите Hive, чтобы использовать новую версию.");
    /// Update dialog primary button that restarts the GUI after an install.
    update_restart_button => ("Restart Hive", "Перезапустить Hive");
    /// Update dialog body after a failed installation.
    update_install_failed_body_template => ("Update failed: {message}", "Не удалось обновить: {message}");
    /// Update dialog primary button that retries a failed installation.
    update_retry_button => ("Retry", "Повторить");
    /// Update dialog button that opens the release notes page.
    update_release_notes => ("Release notes", "Заметки о выпуске");
    /// Update dialog button that closes the dialog.
    update_close => ("Close", "Закрыть");
    /// Heading of the updates block in Settings.
    settings_updates_title => ("Updates", "Обновления");
    /// Settings line showing the installed hive version.
    settings_version_template => ("Version {version}", "Версия {version}");
    /// Update state label while a check is in flight.
    update_status_checking => ("Checking…", "Проверка…");
    /// Update state label when the installed version is current.
    update_status_up_to_date_template => ("Up to date (latest {latest})", "Актуальная версия (последняя {latest})");
    /// Update state label when a newer version is available.
    update_status_available_template => ("Update available: {latest}", "Доступно обновление: {latest}");
    /// Update state label when the last check failed.
    update_status_failed => ("Could not check for updates", "Не удалось проверить обновления");
    /// Update state label while an installation is in flight.
    update_status_installing => ("Installing…", "Установка…");
    /// Update state label after a successful installation.
    update_status_installed_template => ("Installed {latest}; restart Hive", "Установлена {latest}; перезапустите Hive");
    /// Update state label after a failed installation.
    update_status_install_failed => ("Install failed", "Ошибка установки");
    /// Settings button that starts an update check.
    update_check_button => ("Check for updates", "Проверить обновления");
    /// Status line when restarting the GUI after an installation fails.
    update_restart_failed_template => ("Could not restart Hive: {message}", "Не удалось перезапустить Hive: {message}");
    /// Installation failure when no user prefix (home directory) is available.
    update_home_missing => ("Cannot determine the home directory for updates", "Не удалось определить домашний каталог для обновлений");
}

/// Fills `{name}` placeholders in a localized template without panicking on missing keys.
fn fill_template(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut result = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        let after = &rest[start..];
        if let Some(end) = after.find('}') {
            let key = &after[1..end];
            if let Some((_, value)) = pairs.iter().find(|(name, _)| *name == key) {
                result.push_str(value);
                rest = &after[end + 1..];
                continue;
            }
        }
        result.push('{');
        rest = &after[1..];
    }
    result.push_str(rest);
    result
}

/// Topbar update pill label for `latest`.
pub fn update_chip(latest: &str) -> String {
    fill_template(update_chip_template(), &[("latest", latest)])
}

/// Settings line showing the installed version.
pub fn settings_version(version: &str) -> String {
    fill_template(settings_version_template(), &[("version", version)])
}

/// Update state label for an up-to-date check carrying `latest`.
pub fn update_status_up_to_date(latest: &str) -> String {
    fill_template(update_status_up_to_date_template(), &[("latest", latest)])
}

/// Update state label for an available update carrying `latest`.
pub fn update_status_available(latest: &str) -> String {
    fill_template(update_status_available_template(), &[("latest", latest)])
}

/// Update dialog body naming `latest` and the installed `current` version.
pub fn update_dialog_body(latest: &str, current: &str) -> String {
    fill_template(
        update_dialog_body_template(),
        &[("latest", latest), ("current", current)],
    )
}

/// Update state label after installing `latest`.
pub fn update_status_installed(latest: &str) -> String {
    fill_template(update_status_installed_template(), &[("latest", latest)])
}

/// Update dialog body after installing `latest`.
pub fn update_installed_body(latest: &str) -> String {
    fill_template(update_installed_body_template(), &[("latest", latest)])
}

/// Update dialog body after a failed installation with `message`.
pub fn update_install_failed_body(message: &str) -> String {
    fill_template(
        update_install_failed_body_template(),
        &[("message", message)],
    )
}

/// Status line when restarting the GUI after an installation fails with `message`.
pub fn update_restart_failed(message: &str) -> String {
    fill_template(update_restart_failed_template(), &[("message", message)])
}
