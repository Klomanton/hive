# hive — план разработки

> **Historical plan note:** this is the original v1 implementation plan. The RPC/chat/dialog/pipeline
> items (T3, T12, T18, T19 and the `hive-pi` crate) were later removed in favor of console-only
> sessions; see ADR 0014 and `docs/architecture.md` for the current design.


Десктоп-воркспейс для агентов pi: проекты из `~/work`, сессии агентов (живут без окна), история,
уведомления, статусы подписок, пайплайны planner → coder → reviewer, вкладка shell,
чтение/запись в Nexus и Trello с подтверждением.

- Стек: Rust, Iced 0.14; терминал shell-вкладки — собственный PTY на `libc::forkpty` в `hive-term`
  (отклонение от первоначального `iced_term` 0.8, см. `docs/adr/0010-terminal-backend-forkpty.md`),
  Linux/Wayland only.
- Лицензия: MIT. Проект публичный.
- Репозиторий: `~/work/hive`.
- Статус: v1.0 (M0–M6, задачи T1–T24 и T72–T74) реализован; post-M6: `hive-cli doctor`, `scripts/soak.sh`, `scripts/install-check.sh` и `scripts/demo-scenario.sh` автоматизируют проверки критериев §17.1/§17.2/§17.4 (ручные real-GUI/real-pi проверки и полный 2-часовой soak остаются).

## Решения (ADR кратко)

1. **pi по RPC, не через PTY.** `pi --mode rpc` — JSONL по stdin/stdout, официальная точка интеграции
   для кастомных UI. Терминального эмулятора для агентов нет: сообщения, tool-calls и вопросы
   рендерятся нативно (Iced `markdown`), а статус «ждёт меня» берётся из `extension_ui_request`.
2. **Демон владеет процессами.** `hived` держит pi-процессы, SQLite и сокет; GUI (`hive`) — клиент.
   Закрытие окна не убивает агентов; после логина демон поднимается сам (systemd user unit).
3. **Терминал — только для shell.** Вкладка shell на проект — PTY на `libc::forkpty` в `hive-term`
   (ADR 0010 заменил первоначальный `iced_term` + `alacritty_terminal`). Агенты терминал не используют.
4. **История: pi — истина по тексту, hive — по метаданным.** Текст сессии остаётся в
   `~/.pi/agent/sessions/*.jsonl`; в `hive.db` индекс: проект, название, модель, пресет, статус,
   ссылка на файл сессии, ссылка на задачу трекера. Возобновление — `pi --session <path|id>`.
5. **Один pi-процесс на сессию**, сессий на проект — сколько нужно (параллельные кодеры).
6. **Запись в трекеры только после подтверждения.** Чтение — свободно; статусы/комментарии/время —
   через диалог, с очередью и лимитом (Nexus: 60 записей в минуту на сотрудника) и журналом.
7. **Секреты не храним.** Путь к pi (`~/.pi/agent`), Nexus (`~/.config/nexus-cli/auth.json`),
   Trello (`~/.config/trello-sync/`) — только пути.
8. **Модель выбирается при запуске** (`--model provider/id`, затем `set_model`); автопереключение
   подписки остаётся делом pi-расширения `pipeline-model.ts`. Приложение показывает состояние,
   но не подменяет его.
9. **Никаких своих worktree/веток.** Работаем в текущем воркспейсе проекта (решение владельца).

## Структура репозитория

```
Cargo.toml                 # workspace
rust-toolchain.toml
LICENSE                    # MIT
README.md                  # что это, скриншот, установка
crates/
  hive-core/               # домен: Project, Session, Status, Config, пути XDG
  hive-store/              # SQLite (rusqlite), миграции, репозитории
  hive-pi/                 # клиент pi RPC: spawn, JSONL, команды, события, статусы
  hive-mod-api/            # контракт встраиваемых модулей: Item, ActionSpec, trait Module
  hive-mod-demo/           # демо-модуль задач для v1 (фикстуры, dry-run, лимит)
  hive-ipc/                # протокол демон ↔ UI (serde, unix socket)
  hive-daemon/             # бинарь hived
  hive-ui/                 # бинарь hive (GUI, Iced)
  hive-cli/                # бинарь hive-cli (скрипты, бар, диагностика)
  hive-term/               # PTY-панель shell на libc::forkpty (ADR 0010)
contrib/
  systemd/hived.service    # user unit
  omarchy/plugins/<user>.hive/  # QML-виджет бара
  hive.desktop, hive.svg
  PKGBUILD
docs/
  plan.md                  # этот файл
  architecture.md, adr/    # пишется по ходу
```

## Данные

- Конфиг: `~/.config/hive/config.toml` (корни проектов, оболочка, модель по умолчанию, трекеры,
  уведомления, пути CLI).
- Состояние: `~/.local/share/hive/hive.db`, `~/.local/share/hive/logs/`.
- Сокет: `$XDG_RUNTIME_DIR/hive/hived.sock`.
- Канал событий для бара: `~/.local/state/hive/status.json` + `hive events --follow`.

Таблицы `hive.db`: `projects`, `sessions`, `events`, `modules`, `module_items`, `module_actions`,
`settings` (миграции по
`PRAGMA user_version`, WAL).

## Задачи

Каждая задача — одна передача кодеру. Критерии приёмки проверяет ревьюер; команды проверки
запускаются в `~/work/hive`.

### M0. Каркас

**T1. Workspace и гигиена**
Цель: собираемый пустой workspace с проверками.
Файлы: `Cargo.toml`, `rust-toolchain.toml`, `Cargo.toml` каждого крейта, `LICENSE`, `README.md`,
`.gitignore`, `docs/architecture.md` (скелет).
Приёмка: `cargo build --workspace`, `cargo test --workspace`, `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings` — зелёные; `hive --version` печатает версию.

**T2. hive-core: домен и конфиг**
Цель: типы `Project`, `SessionId`, `SessionState {Idle, Running, WaitingUser, Error, Done}`,
`ModelRef`, `Config`; пути XDG без хардкода HOME.
Файлы: `crates/hive-core/src/{lib,config,paths,domain}.rs`.
Приёмка: тесты дефолтов конфига, парсинга `config.toml`, XDG-путей в `tempdir`;
отсутствие `unwrap()` на внешних данных.

**T3. hive-pi: транспорт и протокол RPC**
Цель: спавн `pi --mode rpc`, JSONL-транспорт (деление только по `\n`, CRLF, UTF-8, backpressure),
типизированные команды (`prompt`, `steer`, `follow_up`, `abort`, `get_state`, `get_messages`,
`set_model`, `get_available_models`, `set_thinking_level`, `bash`, `new_session`) и события.
Файлы: `crates/hive-pi/src/{transport,protocol,client,spawn}.rs`, `crates/hive-pi/tests/fake_pi.rs`.
Приёмка: `cargo test -p hive-pi` — прогон против fake-pi: prompt → стрим событий → `get_state`;
корреляция по `id`; частичные строки; ошибки провайдера пробрасываются как типизированные.
Справка для кодера: `/usr/lib/pi-coding-agent/docs/rpc.md`, `rpc-commands.md`, `json.md`,
`rpc-extension-ui.md`, `session-format.md`.

**T4. hive-store: SQLite**
Цель: схема, миграции, репозитории проектов/сессий/событий/`module_actions` (аудит действий модулей).
Файлы: `crates/hive-store/src/{lib,migrations,projects,sessions,events}.rs`, `tests/`.
Приёмка: двойной прогон миграций идемпотентен; CRUD-тесты на временной БД; WAL включён.

### M1. Демон и протокол

**T5. hive-ipc: протокол демон ↔ UI**
Цель: методы `projects.{list,add,remove}`, `sessions.{create,list,resume,close,prompt,steer,abort}`,
`subs.status`, `modules.{list,items,item,act}`, `events.subscribe`, `status`; версия протокола и
понятные ошибки.
Файлы: `crates/hive-ipc/src/{lib,methods,events,error}.rs`.
Приёмка: round-trip serde-тесты; отказ при несовпадении версии; нет `panic` на неизвестном методе.

**T6. hive-daemon: `hived`**
Цель: tokio-демон, unix socket, супервизор pi-процессов, отдельная process group на pi-процесс,
корректное завершение (нет зомби), подписка на события с реконнектом, ротация логов.
Файлы: `crates/hive-daemon/src/{main,server,supervisor,logging}.rs`, `tests/e2e_fake_pi.rs`.
Приёмка: e2e с fake-pi — создание сессии, стрим, `abort`, `kill -TERM` демону гасит детей;
`cargo test -p hive-daemon`.

**T7. CLI `hive-cli`**
Цель: `hive-cli up|down|status --json|projects|sessions|send <id> <text>|focus <id>|events --follow`
(без GUI, для тестов, бара и диагностики). GUI-бинарь — `hive`, демон — `hived`; имена не совпадают.
Файлы: `crates/hive-cli/src/main.rs`.
Приёмка: `hive-cli status --json` валиден по схеме; сценарий целиком из bash; код возврата 0/1.

### M2. Первый полезный UI

**T8. Каркас GUI**
Цель: окно Iced, левая панель проектов (сканирование корней из конфига), `pane_grid` для
сессий, тема (светлая/тёмная, цвета из Omarchy), горячие клавиши базовой навигации.
Файлы: `crates/hive-ui/src/{main,app,theme,views/projects}.rs`.
Приёмка: приложение стартует, показывает реальные папки, headless smoke-тест Iced 0.14
собирает дерево и проверяет N элементов; `cargo test -p hive-ui`.

**T9. Чат-сессия**
Цель: рендер стрима (assistant/user/tool-call блоки) через `markdown`-виджет, ввод с отправкой,
стоп, `steer`, выбор модели и thinking level.
Файлы: `crates/hive-ui/src/views/{chat,message,input,model_picker}.rs`.
Приёмка: подменённый клиент отдаёт сценарий — UI показывает все сообщения, инлайн-код и картинку;
e2e headless.

**T10. Мультисессии на проект**
Цель: создание/переключение/закрытие сессий, статус-индикаторы в списке, вкладки.
Файлы: `crates/hive-ui/src/views/{session_tabs,status_badge}.rs`.
Приёмка: три сессии в одном проекте живут одновременно; счётчики статусов совпадают с `hive-cli status --json`.

**T11. История и resume**
Цель: список сессий из `hive.db`, поиск, открытие прошлой сессии (`pi --session`).
Файлы: `crates/hive-ui/src/views/history.rs`, `crates/hive-pi/src/resume.rs`.
Приёмка: закрыть сессию, найти в истории, продолжить — контекст на месте (сообщения подгружены).

### M3. Статусы, уведомления, подписки

**T12. «Ждёт меня» и подтверждения**
Цель: `extension_ui_request` из pi → диалог в UI (select/confirm/input), ответ обратно;
статус `WaitingUser`; политика автоответа для доверенных запросов (конфиг).
Файлы: `crates/hive-pi/src/ui_bridge.rs`, `crates/hive-ui/src/views/prompt_dialog.rs`.
Приёмка: fake-pi шлёт `extension_ui_request` — UI показывает диалог, ответ доходит до процесса;
таймаут/отмена корректны.

**T13. Уведомления**
Цель: `notify-rust` при `WaitingUser`/`Done`/`Error` только когда окно не в фокусе; дедуп;
настройки; запись `~/.local/state/hive/status.json` для бара.
Файлы: `crates/hive-daemon/src/notify.rs`, `crates/hive-core/src/config.rs`.
Приёмка: тест на дедуп и на «не уведомлять в фокусе»; формат `status.json` покрыт тестом.

**T14. Статусы подписок**
Цель: показ активной и резервной подписки из `~/.pi/agent/pipeline-model-cache.json` и
`pipeline.json`; `pi auth check --provider <p> --json` для готовности; бейдж при ошибке
квоты/баланса из стрима.
Файлы: `crates/hive-core/src/subs.rs`, `crates/hive-ui/src/views/subs.rs`.
Приёмка: подмена файлов на фикстуры — UI показывает expected; отсутствие файлов не ломает
приложение (состояние «неизвестно»).

### M4. Модули внешних источников

Ядро не знает конкретных трекеров: в v1 — контракт, реестр и демо-модуль. Для v1.1 Nexus и Trello
стали внешними модулями-процессами в отдельных репозиториях (T78–T81, ADR 0017); статические
T75–T77 погашены 28.12.2026, прежние T15–T17 погашены 14.12.2026 — номера не переиспользуются.

**T72. Контракт модуля и реестр**
Цель: `hive-mod-api` (трейт `Module`, `Item`, `ActionSpec`, `FieldSpec`, `SideEffect`, `Health`),
реестр с feature-флагами, `[modules] enabled` в конфиге, изоляция: таймаут 3 с, паника/ошибка модуля
не роняет демон; кэш элементов в `module_items`, аудит в `module_actions` (`idempotency_key` unique).
Файлы: `crates/hive-mod-api/src/{lib,item,action,module,registry}.rs`,
`crates/hive-daemon/src/modules/{host,cache,queue}.rs`, `crates/hive-store/src/modules.rs`.
Приёмка: тест с «плохим модулем» (паника и вечный fetch) — демон жив, вкладка в ошибке, таймаут 3 с;
уникальность ключа идемпотентности; пустой реестр работает.

**T73. Демо-модуль и универсальная вкладка источников**
Цель: `hive-mod-demo` (20 элементов из фикстур, действия `status.in_progress`/`status.review`/`comment`,
лимит 5/мин, элемент `demo-error` для деградации); UI-вкладка по универсальной модели (группы,
фильтры, состояние, ссылка), «Запустить агента» по элементу.
Файлы: `crates/hive-mod-demo/src/lib.rs`, `crates/hive-ui/src/views/modules.rs`.
Приёмка: e2e — элементы видны, `demo-error` показывает ошибку модуля, «Запустить агента» создаёт
сессию с контекстом элемента; ядро не содержит ветвлений по id модуля (проверка `grep -r "demo" src/`).

**T74. Действия с подтверждением (общая политика)**
Цель: диалог по `ActionSpec` (поля: текст, длительность, select), предпросмотр payload, dry-run,
последовательная очередь с `rate_limit_per_min`, отказ пользователя ничего не меняет, ошибки → `failed`.
Файлы: `crates/hive-daemon/src/modules/queue.rs`, `crates/hive-ui/src/views/action_dialog.rs`.
Приёмка: тест 70 действий при лимите 60/мин → пауза; dry-run не вызывает `perform` мутирующе;
отказ в диалоге не пишет аудит как `done`; повтор с тем же ключом не дублирует запись.

### M5. Пайплайны и параллельность

**T18. Пайплайн внутри pi**
Цель: запуск пресета (`planner` / `planner-zai`), отображение шагов по tool-call `subagent`,
показ вердикта ревьюера.
Файлы: `crates/hive-pi/src/pipeline_inside.rs`, `crates/hive-ui/src/views/pipeline.rs`.
Приёмка: fake-сценарий с двумя `subagent`-вызовами рендерится как степпер; `VERDICT: APPROVE`
подсвечивается.

**T19. Оркестрация в приложении**
Цель: state machine plan → N кодеров параллельно → ревьюер; контракт плана (нумерованные задачи),
fallback-парсинг; повтор шага вручную.
Файлы: `crates/hive-core/src/orchestrator.rs`, `crates/hive-daemon/src/orchestrator_task.rs`.
Приёмка: интеграционный тест на fake-pi: план из 3 задач → 3 параллельные сессии → ревью → done;
сбой одного кодера не рушит прогон.

**T20. Параллельные агенты и подписки**
Цель: лимит конкурентности, распределение ролей по активной/резервной подписке, ручной override.
Файлы: `crates/hive-core/src/scheduling.rs`.
Приёмка: тест на 6 сессий при лимите 3 — стартуют по 3; override соблюдается.

### M6. Терминал, бар, упаковка

**T21. Вкладка shell**
Цель: `hive-term` — PTY на `libc::forkpty` (ADR 0010, вместо `iced_term`), shell в каталоге проекта,
ресайз, закрытие.
Файлы: `crates/hive-term/src/lib.rs`, `crates/hive-ui/src/views/terminal.rs`.
Приёмка: `echo $PWD` в панели печатает путь проекта; закрытие вкладки не течёт (тест на Drop).

**T22. Виджет бара Omarchy**
Цель: QML-плагин: счётчик работающих/ждущих, цвет, клик → `hive-cli focus <session_id>`.
Файлы: `contrib/omarchy/plugins/<user>.hive/{manifest,BarWidget.qml}`.
Приёмка: `omarchy agent look plugin` без замечаний; при отсутствии демона виджет скрыт.

**T23. Упаковка**
Цель: systemd user unit, `.desktop`, иконка, PKGBUILD.
Файлы: `contrib/systemd/hived.service`, `contrib/*.desktop`, `contrib/PKGBUILD`.
Приёмка: `systemctl --user enable --now hived`; `makepkg -f` собирает пакет; после logout/login
демон поднимается с сохранёнными сессиями.

**T24. Релиз**
Цель: README (что это, установка, скриншоты), `docs/architecture.md`, ADR, CI
(fmt/clippy/test/build), CHANGELOG, тег v0.1.0.
Приёмка: CI зелёный на чистом клоне; инструкция установки проверена с нуля.

## Чего в v1 нет

Свои worktree и ветки; запись в трекер без подтверждения; многопользовательский режим и сервер;
macOS/Windows; темы и кастомизация сверх Omarchy; встроенный diff-вьюер; мобильные клиенты;
собственный терминальный эмулятор для агентов.

## Риски

| Риск | Что делаем |
|---|---|
| `iced_term` 0.8 — нестабильный API | отказ от зависимости: PTY на `libc::forkpty` в `hive-term` (ADR 0010), простая plain-text панель; бэкенд изолирован и при необходимости заменяем |
| pi RPC меняется между версиями | fake-pi контрактные тесты + smoke против реального pi перед релизом; пин версии в README |
| Демон и логин/локскрин | systemd user unit; если сокета нет, GUI открывается локально со строкой статуса (демон поднимают systemd или `hive-cli up`) |
| Действие модуля неверным статусом | только подтверждение, dry-run, аудит `module_actions`, отмена |
| Память/скорость при 10+ сессиях | лимит конкурентности, ленивый рендер истории, профилирование на M5 |

## Порядок работы

1. Задачи идут по номерам; внутри этапа независимые (T5/T7, T72/T73) — параллельно.
2. Каждая задача: кодер → ревьюер → при `REQUEST_CHANGES` правки тому же кодеру и повторное ревью.
3. Ревьюер проверяет: компиляцию, тесты, отсутствие `unwrap` на внешних данных, отсутствие
   секретов в репозитории, соответствие ADR.
4. Ручная проверка этапа — по чек-листу сценария, затем запись в vault (`10-projects/hive.md`).

## Оценка (вечерами, без спешки)

M0 — 3–4 дня, M1 — 5–7, M2 — 7–10, M3 — 3–5, M4 — 4–6, M5 — 7–10, M6 — 4–6.

## v1.1

Состав и задачи продолжения — `docs/plan-v1.1.md` (T25–T35; T28–T31 и T75–T77 погашены 28.12.2026,
добавлены T78–T81): N1 стабильность, N2 внешние модули-процессы (Nexus/Trello в отдельных
репозиториях по JSON-протоколу, ADR 0017), N3 вложения с превью, N4 релиз. Worktree из v1.1
вычеркнут решением владельца 28.12.2026: правило «никаких worktree/веток» (ADR 0009) остаётся,
ADR-10/ADR-11 плана v1.1 не планируются.

## Роадмап

Версии v1.2–v1.8 и правила их пересмотра — `docs/roadmap.md` (T36–T71; T42–T46 отменены
14.12.2026 — агенты на удалённой машине не нужны, удалённые проекты остаются через `ssh` в терминале).

## Спецификация

Поведение и контракты v1.0 — `docs/spec-v1.md` (архитектура, протокол с pi, IPC, статусы, схема БД,
конфиг, НФТ, деградация, критерии готовности). При конфликте спецификация важнее плана.
