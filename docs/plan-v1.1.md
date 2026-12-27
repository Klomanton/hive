# hive — v1.1

> **Note:** this v1.1 plan predates the console-only session mode (ADR 0014). References to
> RPC/fake-pi, native chat UI/images and pipeline orchestration need to be re-scoped against the
> current console architecture before starting these tasks.

Re-scope against ADR 0014 before starting:

- **T25 (doctor)** — doctor done; daemon-crash interrupted marking + resume recovery UI still
  open.
- **T26 (performance and memory)** — native chat history virtualization (`chat_virtual.rs`,
  10 sessions × 500 messages) no longer exists in console mode; needs re-scoping.
- **T27 (tests and CI)** — `scripts/soak.sh` and the acceptance scripts already exist (soak and CI
  partially done).
- **T30 and T34** — refer to `fake-pi` / `pi --mode rpc` sessions / chat image blocks — need
  console equivalents.
- **T31 (worktree lifecycle), T32, T33 (attachments service and preview UI)** — unaffected.
- **T75–T77 (Nexus/Trello modules and their UI)** — unaffected.


Продолжение `docs/plan.md` (v1 = M0–M6, задачи T1–T24). Нумерация задач продолжается.

Решения владельца (14.12.2026):

- **Главное в v1.1** — worktree и ветка на задачу.
- **Второе** — вложения с превью (картинки из задач и из чата).
- **Приоритет качества** — сначала стабильность: новые фичи не начинаются, пока есть падения,
  тормоза или потеря сессий.
- **Триггер** — состав гибкий: фичу можно подтянуть раньше, если она блокирует ежедневную работу.

## Отмена прежнего ADR

В v1 было записано «никаких своих worktree/веток». Для v1.1 это правило меняется:

> **ADR-10.** Приложение умеет worktree, но **никогда не делает их автоматически**. Worktree
> создаётся только явным действием (кнопка в задаче, `hive-cli worktree create`, флаг при запуске
> сессии). Удаление — только с подтверждением и проверкой незакоммиченного.

Причина: изоляция работы агента по задаче без ручных `git worktree add`, при сохранении контроля
у владельца.

> **ADR-11.** Приложение не пушит, не мержит и не удаляет ветки без подтверждения. Единственное
> исключение — работа внутри своего worktree, и то по кнопке.

> **ADR-12** (14.12.2026, решение по архитектуре). Интеграции с внешними источниками задач — не часть
> ядра, а встраиваемые модули по контракту `hive-mod-api`. В v1.0 поставляются контракт, реестр и
> демо-модуль; Nexus и Trello — модули v1.1 (T75–T77). Ядро не содержит ветвлений по конкретному
> трекеру; отключение или падение модуля не влияет на сессии и остальные модули.

## Правило «подтянуть вперёд»

Фича из v1.2+ может быть взята раньше только если выполнены все условия:

1. Без неё ежедневный сценарий обрывается или требует обхода руками каждый день.
2. Прочие задачи этапа не заблокированы.
3. Решение записано в `docs/adr/` одной страницей: что, почему, чем платим.
4. Ни одна задача из N1 (стабильность) не откладывается.

## N1. Стабильность (первый этап, блокирует остальное)

Критерий выхода этапа: `hive doctor` чист, soak-прогон 2 часа без падений, нет открытых P1,
память при 10 сессиях и 5k сообщений ≤ 300 MB, задержка обновления статуса ≤ 200 ms.

**T25. Диагностика и восстановление после сбоя**
Цель: `hive-cli doctor [--json]` (версии, пути XDG, права сокета, целостность БД, готовность pi и
подписок, наличие CLI трекеров); поведение при падении демона: pi-процессы в своей process group
гасятся, сессии помечаются `interrupted`, после рестарта UI предлагает resume из файла pi.
Файлы: `crates/hive-daemon/src/doctor.rs`, `crates/hive-core/src/recovery.rs`,
`crates/hive-ui/src/views/recovery.rs`.
Приёмка: `kill -9` демона → нет осиротевших pi (проверка по `ps` в тесте), после рестарта сессии
в статусе `interrupted` с рабочей кнопкой resume; схема `doctor --json` покрыта тестом.

**T26. Производительность и память**
Цель: виртуализация истории чата (окно + пагинация), ленивый парсинг markdown, кэш раскладки,
профиль запуска; лимит одновременных рендеров.
Файлы: `crates/hive-ui/src/views/chat_virtual.rs`, `crates/hive-ui/src/perf.rs`,
`scripts/bench.sh`.
Приёмка: замеры в `docs/perf.md` — 10 сессий × 500 сообщений: RSS ≤ 300 MB, ввод без лага
(отрисовка кадра ≤ 16 ms на вводе), старт ≤ 1.5 s.

**T27. Тесты и CI**
Цель: убрать flaky, `cargo-nextest`, soak-скрипт (2 часа, 8 сессий с fake-pi), headless e2e
Iced на llvmpipe в CI, запрет `unwrap()` на внешних данных линтом в CI.
Файлы: `.github/workflows/ci.yml`, `scripts/soak.sh`, `clippy.toml`.
Приёмка: три прогона CI подряд зелёные; `scripts/soak.sh --fast` проходит локально за 5 минут.

## N2. Worktree и ветка на задачу

**T28. `hive-git`: операции с git**
Цель: крейт-обёртка: `worktree add/list/remove`, `branch`, `status --porcelain`, `diff --stat`,
`rev-parse`, `fetch`; блокировка операций на репозиторий (`flock` по `.git/hive.lock`);
типизированные ошибки: `NotARepo`, `DirtyWorktree`, `BranchExists`, `PathExists`, `GitInProgress`.
Файлы: `crates/hive-git/src/{lib,worktree,branch,status,lock,error}.rs`, `tests/repo_fixture.rs`.
Приёмка: тесты на временном репозитории (создать/удалить/конфликт имени/занятый lock);
`GitInProgress` ловится при живом `index.lock`; нет паник на не-репозитории.

**T29. Политика имени и расположения**
Цель: схема `hive/<task-key>-<slug>`, путь `~/work/.hive-worktrees/<repo>/<task-key>`, базовая ветка
из конфига (`origin/HEAD` по умолчанию), валидация ключа задачи, дедуп, ограничение длины.
Файлы: `crates/hive-core/src/worktree_policy.rs`, `crates/hive-core/src/config.rs`.
Приёмка: таблица тестов на кириллицу/пробелы/длинные заголовки; одинаковые задачи не создают
второй worktree; путь настраивается конфигом.

**T30. Создание worktree из задачи и привязка сессии**
Цель: из задачи Nexus/Trello — «Начать в worktree»: создаёт worktree, ветку, сессию pi с
`cwd` = worktree, пишет привязку в БД; панель «Рабочее дерево» (ветка, `status`, `diff --stat`,
кнопка открыть shell в этом каталоге).
Файлы: `crates/hive-store/src/worktrees.rs`, `crates/hive-ui/src/views/worktree_panel.rs`,
`crates/hive-ipc/src/methods.rs`.
Приёмка: сквозной тест с fake-pi и временным репо: сессия стартует в worktree, панель показывает
изменённый файл; ручное создание без задачи тоже работает.

**T31. Жизненный цикл worktree**
Цель: завершение — предложить push / PR / merge / удалить (всё по подтверждению); безопасное
удаление блокируется при незакоммиченном; обнаружение осиротевших worktree на старте;
`hive-cli worktree list|prune`; комментарий с именем ветки через модуль источника, если он включён (T75/T76, подтверждение из T74).
Файлы: `crates/hive-git/src/lifecycle.rs`, `crates/hive-ui/src/views/worktree_close.rs`,
`crates/hive-daemon/src/worktree_gc.rs`.
Приёмка: удаление с грязным деревом отклоняется с понятной ошибкой; `prune` убирает только
осиротевшие; push/merge не выполняются в dry-run и без подтверждения.

## N3. Модули Nexus и Trello

Решение 14.12.2026: интеграции с трекерами — встраиваемые модули (контракт v1.0, задачи T72–T74),
а не часть ядра. Здесь — первые два модуля.

**T75. Модуль Nexus**
Цель: `hive-mod-nexus` по контракту T72: чтение `nexus tasks week|overdue|favorites --json` и
`nexus show <id> --json`, действия `status.in_progress` (+таймер), `status.review`, `comment`,
`log_time`, `comment_with_time`; лимит 60 мутаций/мин; dry-run; деградация при отсутствии CLI.
Файлы: `crates/hive-mod-nexus/src/{lib,read,actions,cli,fixtures}.rs`.
Приёмка: контрактные тесты на фикстурах (в `hive-testkit/fixtures/nexus/*`); при отсутствии `nexus`
модуль `health()` возвращает причину, UI её показывает; truncated при 100 элементах.

**T76. Модуль Trello**
Цель: `hive-mod-trello`: доски/колонки/карточки через CLI `trello`, привязки из
`~/.config/trello-sync/links.json`, действия `comment` и `move` (перенос карточки), dry-run.
Файлы: `crates/hive-mod-trello/src/{lib,read,actions,cli}.rs`.
Приёмка: выбор досок/колонок сохраняется в настройках модуля; фикстуры `hive-testkit/fixtures/trello/*`;
перемещение карточки требует подтверждения и dry-run показывает целевой список.

**T77. Включение модулей и UI**
Цель: `[modules] enabled = ["demo","nexus","trello"]`, feature-флаги сборки, вкладка источников с
несколькими модулями, статусы `health()` в UI, общий поиск по элементам.
Файлы: `crates/hive-mod-api/src/registry.rs`, `crates/hive-ui/src/views/modules.rs`.
Приёмка: два модуля одновременно в UI; отключённый модуль не опрашивается; ошибка одного не влияет
на другой (тест на «медленный модуль»).

## N4. Вложения с превью

**T32. Сервис вложений в демоне**
Цель: скачивание вложений элементов модулей (метод `attachments()` контракта модуля; для Nexus
используется `nexus download`), кэш `~/.cache/hive/attachments/<module>/<id>/`,
MIME-сниффинг, лимит размера (25 MB), очередь с отменой, дедуп по хэшу.
Файлы: `crates/hive-daemon/src/attachments.rs`, `crates/hive-mod-api/src/attachment.rs`.
Приёмка: тесты на фикстурах; повторное скачивание не ходит в сеть; отмена не оставляет мусора;
неизвестный MIME → файл кэшируется, но не превьюится.

**T33. Превью в UI**
Цель: сетка миниатюр, генерация thumbnails (кэш), поддержка PNG/JPEG/WebP/SVG (`image` + `resvg`),
просмотр по клику, placeholder и понятная ошибка, «открыть во внешнем просмотрщике».
Файлы: `crates/hive-ui/src/views/attachments.rs`, `crates/hive-ui/src/thumbs.rs`.
Приёмка: e2e headless — 6 картинок разных форматов рендерятся, битый файл не роняет окно;
память не растёт после закрытия просмотра (тест на Drop кэша).

**T34. Картинки из чата pi**
Цель: приём image-блоков из RPC и показ инлайн; вставка картинки из буфера в поле ввода и
отправка в pi.
Файлы: `crates/hive-pi/src/images.rs`, `crates/hive-ui/src/views/chat_image.rs`.
Приёмка: fake-pi отдаёт сообщение с картинкой — она видна; вставка из буфера создаёт вложение
и уходит в `prompt`; большая картинка не блокирует UI.

## N5. Релиз v1.1

**T35. Миграции, документация, релиз**
Цель: миграции БД (`worktrees`, `attachments`, записи модулей), проверка апгрейда с v1.0 на реальной
БД, CHANGELOG, ADR-10/ADR-11, ADR-12 «трекеры — модули», разделы README «worktree» и «модули»,
тег `v1.1.0`.
Файлы: `crates/hive-store/src/migrations/`, `CHANGELOG.md`, `docs/adr/0010-worktrees.md`,
`docs/adr/0011-no-automatic-git-writes.md`, `docs/adr/0012-trackers-as-modules.md`.
Приёмка: апгрейд с копии v1-БД без потерь (тест на фикстуре); `hive-cli doctor` на старом конфиге
не падает; незакоммиченные модули в конфиге не ломают старт; CHANGELOG покрывает все задачи.

## Критерии релиза v1.1

- 2 недели ежедневного использования без P1.
- Soak-прогон 2 часа зелёный, память по T26 в норме.
- Ни одна операция с git или модулем-источником не выполняется без явного действия пользователя.
- Модули Nexus и Trello работают через тот же контракт, что демо-модуль: ядро не изменялось под них.
- Апгрейд с v1.0 проверен на реальной базе.

## Дальше (v1.2+), порядок — решается по факту

| Кандидат | Почему отложен |
|---|---|
| Встроенный ревью диффов (пофайлово, accept/reject, коммит) | Большой кусок UI; сначала hints: панель worktree + внешний diff |
| Другие агенты (opencode, claude, codex) | Ломает ADR-1 (pi RPC как единственный контракт); нужен слой адаптеров; по роадмапу — v1.5 |
| Плагины/публичный API | Тот же контракт модулей, но вынесенный наружу; требует стабильного протокола и версионирования (v1.4) |
| FTS5-поиск по истории, экспорт | Полезно, но не блокирует |
| Автопереключение подписок + учёт остатка | Мешает границе с `pipeline-model.ts`; сейчас только показ |
| Кастомизация (темы, раскладки, vim) | Полировка, не функциональность |
| Кросс-платформа (macOS, Windows) | Linux ещё не стабилен; меняет PTY/webview-часть |

## Оценка

N1 — 3–4 дня, N2 — 7–10, N3 — 8–12 (два модуля + включение в UI), N4 — 4–6, N5 — 2–3.
Итого v1.1: 4–5 недель вечерами при готовом v1.
