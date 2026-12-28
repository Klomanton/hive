# hive 0.3.2 — план (после релиза 0.3.1)

Четыре замечания владельца после обновления 0.3.1:

1. нельзя скроллить терминал вверх/вниз;
2. нет вставки изображений из буфера (как в Orca — картинка сохраняется в `/tmp`, в терминал
   вставляется путь к файлу);
3. процесс `hive` жрёт всё ядро (проверить, не исправлено ли в 0.3.1, и добить);
4. в терминал нельзя вставить вообще ничего — ни картинку, ни текст.

Версия в `Cargo.toml` остаётся 0.3.1; изменения идут в рабочее дерево, CHANGELOG — в
`## [Unreleased]`. Коммиты/теги не делаем (ADR-10/11).

## Замеры CPU (сделаны до правок, 2026-12-28)

- Установленный `/usr/bin/hive` 0.3.1 (PID 549252): главный поток ~64 % одного ядра при
  3 сессиях pi; `hive-ui-tick` и `hive-ui-events` — <1 %.
- Поток событий демона: ~14 `session.output` + ~1.4 `session.state` в секунду.
- Каждое сообщение в iced (`Message::Tick`) вызывает полную пересборку UI и
  `request_redraw()` (`iced_winit`: `if !messages.is_empty() → request_redraw`), т.е. одна
  перерисовка окна на каждое событие.
- Замер отрисовки (`iced_tiny_skia::Renderer`, release, окно 956×1050):
  - пустой workspace приложения — 4.0 мс/кадр;
  - канвас консоли 100×40, один стиль в строке — 7.9 мс/кадр;
  - канвас консоли 100×40, 4 стилевых рана в строке (реальный вывод pi) — **27.9 мс/кадр**.
- Найдена причина: в вендоренном `vendor/iced_tiny_skia/src/text.rs` функция `draw()`
  создаёт `cosmic_text::SwashCache::new()` на каждый вызов отрисовки текстового рана
  (~120 мкс на ран). После выноса `SwashCache` в поле `Pipeline` тот же замер даёт
  **10.9 мс/кадр** (×2.5), т.е. ~14 событий/с × 10.9 мс ≈ 15 % ядра; плюс фильтрация
  невидимых событий и коалесинг тиков опускают это ещё ниже.

## Задача 1 — скроллбек консоли агента (`hive-ui`)

Файлы: `crates/hive-ui/src/console.rs`, `crates/hive-ui/src/views/console.rs`,
`crates/hive-ui/src/app.rs`, тесты `crates/hive-ui/tests/{console,console_view,app_daemon}.rs`.

Поведение:

- `vt100::Parser` для консоли создаётся с историей `SCROLLBACK_LINES = 2000` (сейчас 0).
- `ConsolePane` хранит позицию скролла (строки от живого низа, 0 = живой экран; это
  `Screen::scrollback()`/`Screen::set_scrollback()` из vt100 0.18):
  - `scroll_up(lines)`, `scroll_down(lines)`, `scroll_page_up()`, `scroll_page_down()`,
    `scroll_to_top()`, `scroll_to_bottom()`, `scrollback_offset() -> usize`;
  - позиция всегда клампится к `screen.scrollback_len()`; в alternate screen
    (`screen.alternate_screen()`) скролл выключен (offset 0);
  - `attach_replay()` и `resize()` сбрасывают скролл в 0;
  - если пользователь смотрит историю (offset > 0) и приходит новый вывод, просматриваемое
    содержимое остаётся на месте: `offset += delta(scrollback_len)` с клампом;
  - любой ввод пользователя в консоль (клавиша, вставка) сбрасывает скролл в 0.
- Прокрутка колесом мыши над канвасом консоли: в `canvas::Program::update` обработать
  `canvas::Event::Mouse(mouse::Event::WheelScrolled { delta })` при курсоре внутри `bounds`,
  отдать `canvas::Action::publish(Message::ConsoleScroll(delta.into()))` (`Lines { y }`
  положительный — вверх; `Pixels { y }` переводить в строки через `CELL_HEIGHT`).
  `Message::ConsoleScroll(i32)` в `App::update` двигает скролл активной консоли.
- Клавиши (когда страница Workspace, нет оверлея, активная консоль attached+alive):
  `Shift+PageUp`/`Shift+PageDown` — на страницу, `Shift+Home` — в начало, `Shift+End` — в
  конец. Эти комбинации не должны уходить в PTY; обычные `PageUp`/`PageDown`/`Home`/`End`
  по-прежнему кодируются в ANSI-последовательности (`encode_key` не менять).
- Курсор не рисуется, когда `offset > 0` (`views/console.rs`).
- Индикатор скролла (например, `↑ N` в углу канваса или строке статуса) — по желанию,
  необязателен.

Критерии приёмки:

- Юнит-тесты в `tests/console.rs`: заполнить консоль выводом больше высоты экрана,
  `scroll_up` показывает старые строки в `screen_text()`, `scroll_down` возвращает живой
  экран, клампы на 0 и на длину истории, `attach_replay`/`resize` сбрасывают скролл, при
  `feed()` во время просмотра истории содержимое не «уезжает», в alternate screen скролл = 0.
- Тест в `tests/console_view.rs`: при `offset > 0` курсор не рисуется (или сравнимое
  наблюдаемое свойство), скролл не ломает обычный рендер.
- Тест в `app.rs` (unit) или `app_daemon.rs`: `Message::ConsoleScroll` и Shift-клавиши
  двигают скролл активной консоли, ввод сбрасывает; `Shift+PageUp` не уходит в PTY.
- `cargo test -p hive-ui`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` зелёные.

## Задача 2 — вставка из буфера: текст и изображения через `/tmp` (`hive-ui`)

Файлы: новый `crates/hive-ui/src/clipboard.rs` (+ `pub mod clipboard` в `lib.rs`),
`crates/hive-ui/src/app.rs`, `crates/hive-ui/src/i18n.rs`, тесты
`crates/hive-ui/tests/clipboard.rs` (+ e2e в `app_daemon.rs` при возможности).

Поведение:

- Чтение буфера через `wl-paste` (Wayland-only, как и всё приложение; `wl-clipboard` уже
  установлен на хосте). Путь к бинарю `wl-paste` берётся из `HIVE_WL_PASTE` (для тестов с
  фейковыми скриптами), иначе `wl-paste` из `PATH`. Каталог для картинок — `/tmp`
  (переопределяемый в тестах через параметр/структуру, не через глобальный env, чтобы тесты
  не конфликтовали между собой).
- Определение содержимого: `wl-paste --list-types`; если есть `image/*` — берём `image/png`
  (или первый `image/*`), читаем байты в файл
  `/tmp/hive-paste-<YYYYMMDD-HHMMSS>-<pid>.{png,jpg,webp}` (уникальное имя, права `0600`,
  без перезаписи существующих). Иначе текст: `wl-paste --no-newline` (или
  `--type text/plain;charset=utf-8`), пустой текст = ничего не вставляем.
- Всё чтение буфера — в фоновом потоке (как `updater`/`subs`), результат приходит в UI через
  mpsc-канал + `Wake::notify()` и разбирается в `tick()` (`drain_*_results`). UI-поток не
  блокируется. У запуска `wl-paste` есть таймаут (например, 3 с), зависший процесс убивается.
- Применение к консоли агента (`AppPage::Workspace`, активная консоль attached+alive):
  - текст → байты ввода в PTY через `conn.input.enqueue(...)`; если
    `screen.bracketed_paste()` включён (vt100 0.18 умеет), обернуть в
    `\x1b[200~` + текст + `\x1b[201~`, иначе сырой текст как есть (переводы строк не
    превращать в CR);
  - изображение → в терминал вставляется путь к сохранённому файлу (как в Orca) через тот же
    механизм; после пути добавить пробел;
  - перед вставкой скролл консоли сбрасывается в 0.
- Триггеры: `Ctrl+V` и `Ctrl+Shift+V` (у `Ctrl+V` сейчас `encode_key` отдаёт 0x16 — нужно
  перехватить до `forward_console_key`; в оверлеях и на страницах без консоли поведение как
  раньше). На странице Terminal (shell-вкладка) `Ctrl+V` с изображением дописывает путь в
  поле ввода (`TerminalInputChanged`), текст в поле ввода вставляет сам `text_input` iced
  (не дублировать).
- Ошибки (нет `wl-paste`, таймаут, ошибка чтения) — в строку статуса через `i18n` (en/ru),
  без паник и без вывода содержимого буфера в статус/логи. Пустой буфер — тихий no-op.
- Имя файла/путь не логируется как секрет; содержимое буфера никуда не пишется кроме файла в
  `/tmp`.

Критерии приёмки:

- Тесты в `tests/clipboard.rs` с фейковыми `wl-paste` (shell-скрипты через `HIVE_WL_PASTE`):
  - `list-types` с `image/png` → создан файл с байтами и правами `0600`, возвращён путь;
  - только текст → возвращён текст без обрезки;
  - пустой буфер → `Empty`;
  - отсутствующий/падающий/зависающий `wl-paste` → ошибка/таймаут без паники;
  - уникальность имён при повторной вставке.
- Тест обёртки bracketed paste: включён/выключен режим (через vt100-экран панели),
  непустой текст; путь изображения + пробел.
- Тест в `app.rs`/`app_daemon.rs`: вставка текста доходит до консоли (fake-console видит
  `echo:...` или подобное), `Ctrl+V` не отправляет 0x16 в PTY.
- `cargo test -p hive-ui`, fmt, clippy зелёные.

## Задача 3 — CPU: рендер и лишние перерисовки (`hive-ui`, `vendor/iced_tiny_skia`)

Файлы: `vendor/iced_tiny_skia/src/text.rs`, `crates/hive-ui/src/client.rs`,
`crates/hive-ui/src/app.rs`, тесты `crates/hive-ui/tests/{client,app_daemon}.rs`,
`crates/hive-ui/tests/draw_bench.rs` (новый, `#[ignore]` — ручной замер).

Поведение:

1. **SwashCache в `Pipeline`.** В `vendor/iced_tiny_skia/src/text.rs` добавить
   `swash_cache: cosmic_text::SwashCache` в `Pipeline` (создаётся в `new()`, пересоздаётся в
   `load_font()`), передавать `&mut self.swash_cache` в `draw()` вместо
   `cosmic_text::SwashCache::new()` на каждый вызов. Комментарий в коде, почему (вендоренный
   патч, как shadow-clipping), и строка в CHANGELOG.
2. **Не будить UI выводом скрытых сессий.**
   - В `App` держать общий `Arc<Mutex<Option<String>>>` с id активной консоли (обновлять при
     смене активной вкладки/создании/закрытии/attach).
   - `subscribe_with_wake` (или новый метод) получает этот handle; `event_reader_loop` для
     `session.output` неактивной сессии не кладёт событие в канал и не будит wake (иначе
     неограниченный канал растёт в памяти). Прочие события (состояния, created/updated/
     removed) идут как раньше.
   - `app.rs`: при смене активной вкладки отцеплять консоли неактивных сессий
     (`detach()`), чтобы `ensure_console_attached` при возврате заново брал
     `sessions.terminal` replay (512 КиБ кольцо демона покрывает всё пропущенное).
     Инвариант порядка (сначала обновить active-handle, потом запрос snapshot; события с
     seq > snapshot.seq уже не отбрасываются) зафиксировать комментарием и тестом.
3. **Коалесинг тиков.** `tick_stream` отдаёт `Message::Tick` не чаще одного раза в
   `MIN_TICK_INTERVAL` (33 мс, 30 fps): первый тик после простоя — сразу (существующий тест
   `tick_stream_wakes_promptly_on_notify_and_stays_quiet_without_it` требует < 40 мс),
   серия notify в пределах интервала склеивается в один тик, reconnect-poll работает как
   раньше.
4. **Ручной бенчмарк** `crates/hive-ui/tests/draw_bench.rs` с `#[ignore = "manual perf bench"]`:
   рендер канваса консоли 100×40 (несколько стилей в строке) через
   `iced_tiny_skia::Renderer` и `iced_runtime::user_interface::UserInterface` (как в замерах
   выше), печатает мс/кадр. Запуск: `cargo test -p hive-ui --test draw_bench --release -- --ignored --nocapture`.

Критерии приёмки:

- `draw_bench` в release: канвас 100×40 с несколькими стилями ≤ ~13 мс/кадр (было 27.9).
- Тест в `tests/client.rs`: `session.output` неактивной сессии не будит `Wake` и не попадает
  в канал; вывод активной — будит; смена активной через handle работает.
- Тест в `tests/app_daemon.rs`: две сессии; вывод неактивной не вызывает тиков/перерисовок
  (счётчик тиков или отсутствие событий в канале); при переключении на неё экран содержит
  весь пропущенный вывод (replay).
- Тест коалесинга тиков: серия notify → не больше ожидаемого числа `Message::Tick` за
  интервал; первый тик — быстро; без notify — тишина.
- `cargo test --workspace`, fmt, clippy зелёные.
- Отчёт кодера: замер CPU процесса `hive` (по `/proc/<pid>/stat`) до/после, если получится
  запустить GUI на текущем Wayland-дисплее; минимум — цифры `draw_bench` до/после.

## Задача 4 — документация и CHANGELOG

- `CHANGELOG.md`: раздел `## [Unreleased]` — Added (скроллбек консоли: колесо,
  Shift+PageUp/PageDown/Home/End; вставка текста и изображений из буфера через `wl-paste`,
  картинки в `/tmp/hive-paste-*`, путь вставляется в терминал), Fixed (CPU: SwashCache в
  вендоренном iced_tiny_skia, не будим UI выводом скрытых сессий, коалесинг тиков).
- `README.md`: управление консолью (прокрутка, вставка), зависимость `wl-clipboard`,
  обновить Known limitations.
- `docs/testing.md`: строки про новые тесты (`clipboard.rs`, `draw_bench.rs`,
  скроллбек, коалесинг тиков, фильтрацию скрытых сессий).
- `views/shortcuts.rs`: при желании добавить строки про прокрутку/вставку.
