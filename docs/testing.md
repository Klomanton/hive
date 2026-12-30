# Testing

hive has one Cargo test suite. v1.0 (M0–M6: T1–T24 and T72–T74) is implemented and
all specification skeletons have been promoted, so no `#[ignore = "blocked by Tn"]`
skeletons remain anywhere in the workspace: `cargo test --workspace` runs the whole
suite (the only ignored test is the manual perf bench `hive-ui/tests/draw_bench.rs`,
`#[ignore = "manual perf bench"]`). The skeleton convention below is kept for future tasks.

## Running tests

```bash
scripts/test-foundation.sh              # fmt + clippy + tests (CI gate)
cargo test --workspace                  # the whole suite; no ignored skeletons remain
scripts/test-spec.sh                    # per-task skeleton summary; 0/0 for all tasks, ALWAYS exits 0
cargo test -p hive-ui -- --ignored      # runs the manual draw_bench perf benchmark (no other ignored tests)
cargo test -p hive-ui --test draw_bench --release -- --ignored --nocapture  # manual perf bench
cargo test -p hive-daemon -- --ignored
cargo test close_then_resume_preserves_history_row_and_messages_compat
cargo test -p hive-term console -- --list  # list tests in one binary
```

- `scripts/test-foundation.sh` runs `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
  It must stay green at every commit.
- Vendored renderer tests: `cargo test -p iced_tiny_skia` runs the `vendor/iced_tiny_skia` unit tests, including the `text::tests::empty_glyphs_are_negatively_cached` regression test for the negative cache of empty (zero-area) glyphs such as spaces.
- `cargo test --workspace` runs the whole suite (0 ignored except the manual
  `hive-ui/tests/draw_bench.rs` perf benchmark, which is `#[ignore = "manual perf bench"]`); the
  exact test count changes over time, so do not hard-code expectations in docs or CI.
- `scripts/test-spec.sh` runs `cargo test --workspace --no-fail-fast -- --ignored`,
  parses the `test ... ok/FAILED` lines together with the `#[ignore = "blocked by Tn"]`
  attributes in `crates/*/tests/*.rs` and prints a compact per-task summary
  (passed/failed for T8, T9, ..., T74). In v1.0 it reports passed=0 failed=0 for
  every listed task, including T21–T24, because no ignored skeletons remain. It
  always exits 0: if the test build itself fails, the script prints the failure
  tail, so it is safe to run in CI without gating the build.
- To run one crate's skeletons use `cargo test -p <crate> -- --ignored`; in v1.0
  this runs 0 tests and exits 0. While a task is still open, Cargo exits non-zero
  because its skeletons are red.

### Debug and acceptance scripts

These standalone scripts complement `cargo test` (they need `bash` and `python3`, and
binaries or build tools as noted):

- `scripts/soak.sh [--fast|--seconds N|--sessions N|--scenario NAME]` — starts a private
  `hived` in a temp sandbox with fake-console, keeps console sessions prompting until the
  deadline and checks responsiveness, session errors and peak daemon RSS (`<= 300 MB`). Defaults
  are 7200 s (2 hours) and 8 sessions; `--fast` selects the 300 s T27 acceptance run.
  `HIVE_SOAK_NO_BUILD=1` skips `cargo build` and `HIVE_BIN_DIR` points at existing
  `hived`/`hive-cli`/`fake-console` binaries. Contract and 3 s smoke tests live in
  `crates/hive-cli/tests/soak.rs`.
- `scripts/install-check.sh [--package PATH|--skip-package]` — builds the Arch package
  with `makepkg`, extracts it into a temporary staging root, checks layout and optional
  `desktop-file-validate`/`systemd-analyze` validators, then runs the staged `hived` in a
  hermetic sandbox through `hive-cli up`, `doctor --json`, `status --json` and `down`.
  `HIVE_INSTALL_CHECK_SKIP_PACKAGE=1` with `HIVE_INSTALL_CHECK_PKG=<path>` reuses a
  prebuilt package. Contract tests live in `crates/hive-cli/tests/install_check.rs`.
- `scripts/demo-scenario.sh [--skip-cargo-tests]` — headless walkthrough of the spec §17.1
  demo phases (install sanity/doctor, project and console session, console input, stop, history
  and resume, demo module action, console e2e, shell tab, bar status/focus, shutdown) in
  hermetic sandboxes with fake-console, printing PASS/FAIL per step and `RESULT: PASS|FAIL`.
  `HIVE_DEMO_NO_BUILD=1` skips the build and `HIVE_BIN_DIR` points at existing binaries.
  Contract and fast smoke tests live in `crates/hive-cli/tests/demo_scenario.rs`.

### Skeleton convention

M6 (T21–T24) is implemented and all of its skeletons were promoted to the green
suite; no `#[ignore = "blocked by Tn"]` skeletons remain anywhere in the workspace
(`cargo test --workspace` runs everything, and `scripts/test-spec.sh` reports
passed=0 failed=0 for all tasks). The convention is kept for future tasks: a test
for a task that is not implemented yet is added in the same shape as the finished
test, but marked with:

```rust
#[test]
#[ignore = "blocked by C4"]
fn console_session_renders_banner_headlessly() {
    // calls hive-daemon / hive-ui APIs and asserts the spec behaviour
}
```

The API it calls exists and compiles; the owning crate contains a stub with
`todo!("T18: ...")` (or a minimal placeholder implementation). Consequently:

- `cargo test --workspace` stays green and the workspace always builds.
- `scripts/test-spec.sh` shows the task as red until its stub is implemented.
- When the task is implemented, its skeleton tests pass; remove the `#[ignore]`
  attribute so they become part of the green suite. Do not change the test body
  when promoting; if the spec changed, update the test in the task itself.

Earlier waves promoted the already-passing gap tests out of the skeleton set (for example
`close_then_resume_preserves_history_row_and_messages_compat`,
`status_file_serializes_with_exact_spec_schema`, `license_is_mit`,
`upgrade_from_schema_v1_preserves_data_and_adds_module_tables` and
`kernel_does_not_branch_on_demo_module_id`). v1.0 tasks were promoted to the green suite
(`scripts/test-spec.sh` reports passed=0 failed=0 for every task). Console-only mode later
removed the RPC/chat/dialog/pipeline tests (T3, T12, T18, T19) along with the `hive-pi` crate
and added `RawPty`/console tests (rows C1–C3 below); no task is red or mixed in the table.

## Test layers

| Layer | Crates / files | What it covers |
|---|---|---|
| Unit and contract | `hive-core/tests/{config,domain,paths,scheduling,subs}.rs`, `hive-ipc/tests/{methods,protocol,resync}.rs`, `hive-mod-api/tests/contract.rs`, `hive-mod-demo/tests/demo.rs`, `hive-testkit/tests/{fake_pi,fake_module,fixtures,fake_console}.rs`, `hive-daemon/src/{program_status,titles,supervisor}.rs` unit tests | Config defaults/parsing (`default_preset`, secret rejection), domain serde, XDG paths, scheduling, IPC method/event names and round-trips, resync on seq gap, module contract/registry/idempotency, demo module fixture behaviour, fake-pi and fixture contracts; `fake_module.rs` drives the `fake-module` external process over stdio (`normal_mode_handshake_and_methods`, `crash_start_exits_with_code_three_without_hello`, `call_log_records_hello_and_methods`, `hello_modes_report_invalid_handshake_values`, `failure_flags_and_id_override`); the incremental OSC 7501 program status parser (all five states, ST/BEL terminators, split chunks including inside `7501;`, foreign OSC, clear/unknown, msg decoding, oversize recovery); auto-title unit tests in `src/titles.rs` (`find_session_file_matches_exact_and_suffix_and_prefers_newest`, `find_session_file_prefers_most_recently_modified_match`, `first_user_text_skips_bad_and_empty_lines_and_joins_blocks`, `first_user_text_handles_string_content_and_partial_last_line`, `sanitize_generated_title_strips_prefix_quotes_and_punctuation`, `sanitize_generated_title_caps_at_64_chars_with_ellipsis`, `fallback_title_uses_first_line_strips_markers_and_caps_at_60`, `title_prompt_truncates_user_text_on_char_boundary`), terminal snapshot replay unit tests in `src/supervisor.rs` (`snapshot_replay_restores_alt_screen_mouse_mode_and_contents_after_ring_eviction`, `snapshot_replay_keeps_primary_screen_history_and_input_modes`, `snapshot_replay_reflects_resize`), `is_auto_session_title_matches_gui_placeholders_and_rejects_custom_titles` in `hive-core/tests/domain.rs`, and fake-console print-mode tests (`print_mode_prints_default_title_without_banner`, `print_mode_prints_configured_title_and_records_argv`, `print_mode_can_fail_without_output`, `print_flag_after_double_dash_does_not_enter_print_mode`, `print_mode_delay_waits_before_printing`) |
| Store | `hive-store/tests/{store,busy_retry,history,modules,upgrade}.rs` | SQLite schema, idempotent migrations (WAL), CRUD/filters/history ordering, busy retry, module tables and idempotency index, v1→v2 upgrade preserving rows |
| Daemon e2e over the unix socket | `hive-daemon/tests/*.rs` | Real `hived` listening on a temp unix socket with `DaemonOptions.pi_bin = fake-console` and a temp project dir; `common/mod.rs` provides `DaemonRuntime`, `TestConn`, `create_session`, `wait_for_state`, `wait_for_banner`, `write_config` and `EnvGuard`. In-process tests use `hive_testkit::SandboxEnv`, which points all four `HIVE_*_DIR` variables as well as `HOME` and `XDG_*` (`XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_RUNTIME_DIR`) at a temp sandbox and serializes env mutation. Covers handshake, session lifecycle, events, shutdown/SIGTERM child cleanup, concurrency and resume; `console_e2e.rs` covers replay ring/ephemeral `session.output`, argv/config defaults/`initial_prompt`, input/resize/messages compatibility, exit codes, abort/close group kill, resume and queued sessions; `supervisor_console.rs` covers waiter/reader independence, grandchild PTY cleanup, rapid exits, spawn failures and `start_io`. M3 layers: notifier/status file (`notify.rs`, `notify_daemon.rs`), daemon notification lines and focus-file suppression (`notify_daemon.rs`), auth-check subprocess tests with fake executable shell scripts (`subs_daemon.rs`), `subs.status` readiness and `subs.changed` quota errors (`subs_status.rs`, `subs_daemon.rs`); M4 layers: host isolation/timeout/panic (`modules_host.rs`), cache TTL/stale fallback and filter-on-read (`modules_cache.rs`), action queue/rate limit/idempotency/audit (`modules_action_queue.rs`), demo module IPC/e2e (`modules_e2e.rs`), external module process adapter (`modules_external_host.rs`: full flow/call log, api_version/id/semver handshake failures, hang timeout isolation, crash respawn, unavailable health, rejected configure, error-code mapping, registry warnings) and daemon-level external module e2e (`modules_external_e2e.rs`: happy path over IPC with audit and call log, incompatible api_version degradation, hanging module not blocking other connections, crash isolation with lazy respawn, disabled module never spawned); M5 layer: concurrency queue/limit/abort/prompt/resume/close-queued (`concurrency.rs`); M6 layer: the 5 s `status.json` heartbeat (`notify_daemon.rs`); auto-title e2e (`session_titles.rs`: `title_is_generated_from_first_user_message`, `custom_title_is_not_replaced`, `failed_generation_falls_back_to_first_message`, `resume_with_placeholder_title_generates_title`, `rename_during_generation_is_not_overwritten`, `queued_session_gets_title_when_it_starts`, `resume_uses_explicit_legacy_session_file_for_title`); `program_status.rs` covers live OSC 7501 session states (`PI_PROGRAM_STATUS=1` in the spawned pi env, `done`/`blocked <-> waiting_user`, `working <-> running`, `idle`, `error` with `last_error`, ignored `clear`, `session.state` events and `status.json` counts) and late reports after close/abort not resurrecting a terminal state |
| CLI and acceptance scripts | `hive-cli/tests/{cli,doctor,bar_widget,packaging,release,release_packaging,update,soak,install_check,demo_scenario}.rs` | `hive-cli` binaries and shell-level lifecycle; `hive-cli doctor [--json]` read-only diagnostics over `version`, `paths`, `config`, `socket`, `database`, `pi`, `subs`, `modules` and `trackers` (fresh sandbox, invalid config/secret rejection with redacted TOML values, corrupted database, socket permissions, read-only database inspection that leaves a healthy DB byte-identical and fails future schema versions, bounded `pi --version` probe with a hanging child process group, live fake-console lifecycle); text output is `[ok|warn|fail] <name>: <detail>` plus a summary line, `--json` is `{ok, checks: [{name, status, detail}], summary: {ok, warn, fail}}`, and it exits 0 unless any check fails (warnings keep exit 0) in `doctor.rs`; bar widget QML/manifest contract, hidden-when-absent and hostile-status sanitisation; packaging files (systemd user unit, desktop entry, icon, PKGBUILD); release deliverables, CI and license contracts; script contracts and fast smokes for `scripts/soak.sh`, `scripts/install-check.sh` and `scripts/demo-scenario.sh` (all green in v1.0); release packaging scripts, tarball layout, `.deb`/`.rpm` builds (skipped without `dpkg-deb`/`rpmbuild`) and the release workflow contract in `release_packaging.rs` |
| Updater | `hive-update/tests/update.rs`, `hive-cli/tests/update.rs`, `hive-ui/tests/{update_notice,update_install}.rs` | `hive-update` against a local mock GitHub server: semver comparison (`newer`, equal/older, multi-digit minor versions), request headers, invalid tag/broken JSON/HTTP errors, missing tarball or `SHA256SUMS` asset, sha256 verification, unsafe archive entries (traversal, absolute paths, symlinks, missing bins), archive size limit, two-phase install with modes leaving the prefix untouched on failure, `permission_denied_is_reported_and_prefix_is_untouched` (no sudo wording), `user_layout_installs_into_share_systemd_and_rewrites_exec_lines`, `system_layout_writes_unit_to_lib_systemd_with_absolute_exec`, `prefix_with_space_produces_quoted_exec_lines`, `reinstall_replaces_changed_files_idempotently`, `missing_exec_line_fails_and_leaves_prefix_untouched`, `layout_for_prefix_matches_user_prefix_only`, `daemon_helpers_report_missing_socket`; `hive-cli update` against the mock server in a temp sandbox (`HOME`/`XDG_*`/`XDG_RUNTIME_DIR` isolated, `PATH` prefixed with a logging stub `systemctl` shim and a stub `sudo` that records any invocation) so the user-local `systemctl --user daemon-reload` is recorded rather than run: `--check` text/`--json`, default user-local install without sudo, unwritable prefix exit 1 without sudo, PATH shadow warning, install into `--prefix` without starting a daemon, `--apply-staged` rejected as unknown, daemon restart, already-up-to-date, unreachable API exit 1, unknown flag exit 2; GUI (`update_notice.rs`, 7 tests): check runs only from `App::new`/manual start, mock API check, topbar pill and update dialog, up-to-date, silent failure, Settings Updates block, overlay/Esc behavior; GUI install (`update_install.rs`, 10 tests): user-layout install and Restart Hive action, checksum mismatch failure, duplicate install/dismiss ignored while installing, idle/up-to-date install ignored, socket without daemon skips restart, Settings install/retry buttons and status texts (an install started from Settings opens the update dialog, stays modal while Installing and shows the Installed body and `Restart Hive` after completion), `check_updates_is_ignored_while_installing_and_install_still_succeeds`, `check_updates_is_ignored_while_installing_and_failure_keeps_message`, `install_without_user_prefix_fails_with_readable_message`, `new_update_messages_are_translated_in_both_languages` |
| UI view models and Iced views | `hive-ui/tests/*.rs` | Pure view-model tests (projects, sessions, console key encoding/grid size in `console.rs`, history, modules, action dialogs, subs, terminal tabs, cached theme in `theme.rs`, Orca style tokens in `orca_style.rs`, seq-gap resync in `app_resync.rs`) plus Iced 0.14 headless render tests (`gui_smoke.rs`, `session_tabs_view.rs`, `history_page.rs`, `modules_page.rs`, `action_dialog_page.rs`, `terminal_page.rs`, `ui_completeness.rs`, `console_view.rs`) that build the real view `Element`s and materialize the widget tree with `iced::advanced::widget::Tree::new` (tiny-skia renderer features, no window or GPU; `App::local` requires no HOME, theme file or daemon), and daemon integration tests over the unix socket (`client.rs`, `app_daemon.rs`, `history_page.rs`, `subs_refresh.rs`, `modules_page.rs`, `action_dialog_page.rs`) against fake-console or minimal stub servers with `SandboxEnv`. M3 adds subscriptions view/page tests (`subs_view.rs`, `subs_page.rs`, `subs_refresh.rs`, including local-mode fixture loading, quota red badge, and background Refresh) and focus-file tests (`ui_focus.rs`). M4 adds source-module view-model/page tests (`modules_view.rs`, `modules_page.rs`: grouping, filters, error isolation, Run agent, English page strings) and action dialog tests (`action_dialog.rs`, `action_dialog_page.rs`: field validation, dry-run preview, confirm/cancel). Console-only mode adds console pane/input encoding tests (`console.rs`), Orca palette/canvas tests (`console_view.rs`), terminal attach/input/resize/resync tests (`app_daemon.rs`, `app_resync.rs`, `client.rs`, `history_page.rs`), and live program-status badge transitions in `app_daemon.rs` (`app_tab_badge_follows_console_program_status`: `status:done` -> `WaitingUser`, `status:working` -> `Running`). M6 adds shell terminal view-model/page tests (`terminal_view.rs`, `terminal_page.rs`); 0.3.2 adds console scrollback tests (`console.rs`: `scrollback_moves_through_history_and_clamps`, `attach_replay_and_resize_reset_scrollback`, `feed_keeps_scrolled_history_anchored`, `scrollback_is_capped_at_configured_capacity`, `alternate_screen_disables_scrollback`; `console_view.rs`: `cursor_is_not_drawn_while_viewing_history_and_scroll_keeps_rendering`, `wheel_delta_converts_to_scroll_lines`), clipboard paste tests (`clipboard.rs` with fake `wl-paste` shell scripts via `HIVE_WL_PASTE`: `image_png_is_saved_to_private_file_and_path_returned`, `first_image_mime_is_used_when_png_is_absent`, `text_is_returned_without_truncation`, `empty_clipboard_is_empty`, `missing_wl_paste_is_unavailable`, `failing_wl_paste_is_error_without_output_leak`, `hanging_wl_paste_is_killed_on_timeout`, `repeated_image_pastes_get_unique_names_without_overwrite`, `from_env_uses_hive_wl_paste_override`, `bracketed_paste_wrapper_follows_vt100_screen_mode`, `image_payload_is_path_plus_space_and_empty_has_none`), and CPU/paste app tests (`app.rs` unit: `tick_stream_coalesces_notify_bursts_into_bounded_ticks`, `paste_shortcut_detects_ctrl_v_and_ctrl_shift_v_only`, `clipboard_image_on_terminal_page_appends_path_and_ignores_text`, `clipboard_errors_are_reported_via_i18n_without_contents`, `console_paste_resets_scrollback_to_live_screen`; `app_daemon.rs`: `hidden_session_output_does_not_tick_and_is_replayed_on_switch`, `console_scroll_messages_and_shift_keys_move_history_and_input_resets`, `clipboard_paste_text_reaches_console_and_ctrl_v_does_not_send_0x16`; `client.rs`: `hidden_session_output_does_not_wake_or_queue_and_active_switch_works`). 0.4.1 adds console mouse reporting and selection tests (`console.rs`: `encode_mouse_wheel_*`, `selection_*`; `console_view.rs`: `wheel_*`, `mouse_drag_publishes_selection_start_update_and_end`, `mouse_press_on_dead_or_disconnected_pane_publishes_nothing`, `selected_cells_paint_selection_background_without_touching_neighbours`, `console_font_advance_matches_cell_grid_without_row_bleed`; `clipboard.rs` with fake `wl-copy` via `HIVE_WL_COPY`: `write_text_uses_hive_wl_copy_override_and_copies_exact_text`, `missing_wl_copy_is_unavailable`, `hanging_wl_copy_is_killed_on_timeout`, `write_text_serializes_rapid_successive_copies`; `app_daemon.rs`: `console_mouse_wheel_reaches_pty_when_child_enables_mouse_reporting`, `console_selection_drag_reads_cells_and_clipboard_error_sets_status`, `console_mouse_messages_are_ignored_and_selection_cleared_while_overlay_open`). 0.4.2 adds console selection robustness tests (`console.rs`: `selection_of_whitespace_cells_is_copied`, `feed_clears_selection_when_screen_scrolls_or_rewrites_cells`, `feed_during_active_drag_keeps_selection_until_drag_ends`; `console_view.rs`: `scrim_stack_still_dispatches_console_mouse_messages`, `cursor_moves_inside_same_cell_publish_one_selection_update`, `lost_release_resets_drag_on_cursor_leave_unfocus_and_missing_position`, styled-cell tint case of `selected_cells_paint_selection_background_without_touching_neighbours`; `app.rs` unit: `console_scroll_is_ignored_while_overlay_open`; `views/console.rs` unit: `console_font_size_assumes_zero_point_six_em_cell_advance`, `mix_color_blends_channels_with_exact_integer_arithmetic`). Settings GUI tests (`settings.rs`, 20 tests) cover the settings dialog, validation and config writes, including the concurrency limit: `settings_save_persists_concurrent_session_limit`, `settings_save_rejects_invalid_concurrency_and_writes_nothing`, `settings_view_renders_concurrency_field_and_hint`, `settings_save_applies_concurrency_limit_to_running_daemon_without_restart`, `settings_save_keeps_dialog_open_when_daemon_rejects_concurrency_limit`, `settings_save_with_unchanged_concurrency_skips_daemon_apply`. 0.4.x adds automatic session titles in `app_daemon.rs` (`generated_title_updates_open_tab_header_and_history`: a generated title published via `sessions.updated` updates the open tab, `active_pane_title()` and an already-open History view), and persisted GUI tab state tests: daemon e2e in `ui_state.rs` (`tabs_order_active_and_stopped_tab_restore_after_gui_restart`, `closed_tab_is_not_restored_on_next_start`, `unknown_saved_ids_are_pruned_and_stale_active_falls_back`, `corrupt_or_future_version_state_falls_back_to_all_live_sessions`, `pre_connect_state_is_untouched_until_daemon_connects_then_restored`, `sessions_updated_and_state_events_leave_ui_state_byte_identical`, `local_app_never_writes_ui_state`), resync order preservation in `app_resync.rs` (`resync_preserves_saved_tab_order_and_active_over_snapshot_order`), unit tests in `src/ui_state.rs`, and the tab reorder test in `sessions.rs` (`reorder_places_saved_order_first_and_keeps_unknown_tabs_stable`). 0.4.7 adds terminal re-attach replay tests (`app_daemon.rs`: `console_mouse_wheel_survives_reattach_after_ring_eviction` and `console_mouse_wheel_survives_reattach_on_alternate_screen`, where `mouse:on` (optionally after `alt:on`) then `spam:12000` evicts the 512 KiB output ring, the tab is switched away and back, and the replayed console still has the same screen mode and reports wheel mouse events to the PTY). `draw_bench.rs` is a manual, `#[ignore = "manual perf bench"]` render benchmark (100×40 console canvas, multi-style lines, prints ms/frame) |
| Terminal (`hive-term`) | `hive-term/tests/console.rs`, `hive-term/tests/terminal.rs` | `console.rs`: real Linux PTY `RawPty` (forkpty with winsize before exec): raw ANSI output, `TERM=xterm-256color`/`COLORTERM=truecolor` defaults and overrides, write/read input, resize, exit status (`Exited`/`Signaled`), kill process group/descendants, idempotent close/drop. `terminal.rs`: plain-text ANSI-stripped shell `TerminalPane` (`echo_pwd_prints_project_path`, `output_markers_arrive_in_order`, `resize_before_and_after_output_succeeds`, `close_kills_shell_and_its_children`, `drop_kills_shell_process`, `two_panes_are_independent`; not a full terminal emulator for the shell tab, ADR 0010) |
| Shared fixtures, fake-console, fake-pi and fake-module | `crates/hive-testkit/` | `fixtures/` tree, `fake-console` binary/scenario line protocol (including `spam:<n>`, which writes `n` filler lines in 256 KiB chunks to evict the daemon's 512 KiB output ring, plus `alt:on`/`alt:off` for the alternate screen), the legacy `fake-pi` scenario runner, the `fake-module` external module process (JSON-lines stdio protocol with `normal`/`hang-start`/`hang-call`/`crash-start`/`crash-call`/`bad-api-version`/`bad-version`/`wrong-id` modes, call log and failure flags via `FAKE_MODULE_*`), and the `SandboxEnv` XDG/env isolation guard used by in-process daemon tests |

### Sandbox helper (`hive_testkit::SandboxEnv`)

In-process daemon tests and `hive-daemon/tests/shutdown.rs` construct `SandboxEnv::new()`, which creates a temporary `config/`, `data/`, `state/` and `run/` tree, sets `HIVE_CONFIG_DIR`, `HIVE_DATA_DIR`, `HIVE_STATE_DIR` and `HIVE_RUNTIME_DIR` to it, and also points `HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_RUNTIME_DIR` into the sandbox so `App::new` resolves the Omarchy palette path inside the sandbox instead of the real HOME; it holds a process-wide lock until drop while restoring the previous env values. Tests pass `env.socket_file()` / `env.db_file()` in `DaemonOptions` (or as `hived` CLI arguments) so no test reads `~/.config/hive/config.toml` or writes under the real HOME. `hive-cli/tests/cli.rs` sets the same variables per `Command` for its child processes. The standalone headless UI tests bypass the environment entirely: they build the app with `App::local(config)` (built-in cached theme, no config/theme reads, no daemon connection), and `theme.rs` verifies that `App::local` works with a temporary `HOME` (guarded by a drop guard and mutex) and that `ThemeState::load_from(path)` / `load_omarchy_palette(path)` read an explicit palette file with a safe fallback; only the daemon-backed UI tests (`client.rs`, `app_daemon.rs`, `history_page.rs`, `modules_page.rs`, `action_dialog_page.rs`) use `SandboxEnv` with fake-console, while `app_resync.rs` speaks the protocol to a minimal in-process fake unix-socket server.

### Fixture layout (`crates/hive-testkit/fixtures`)

- `pi/` — legacy pi RPC event streams still used by `hive-testkit` tests and `fake-pi`
  (`basic_run`, `slow_stream`, `tool_run`, `ask_user`, `quota_error`, `compaction_retry`,
  `inline_code`, `queue_update`, `pipeline_inside`, `pipeline_request_changes`,
  `plan_three_tasks`, `review_approve`, `review_request_changes`, `get_state_response`,
  `unknown_event`).
- `scenarios/` — fake-pi scenarios driven via `--scenario`: `basic_run`, `ask_user`,
  `ask_user_select`, `ask_user_timeout`, `ui_notify`, `crash`, `slow_stream`, `quota_error`,
  `generic_provider_error`, `echo_state`, `session_history`, `ui_two_requests`,
  `review_approve`, `review_request_changes`, `resume_race` (detached holder delays old-pipe
  EOF after SIGKILL). Console e2e tests use `fake-console` directly, not these scenarios.
- `modules/` — `demo_items.json` for `hive-mod-demo` (20 items including `demo-error`).
- `subs/` — `pipeline.json`, `pipeline-model-cache.json`.
- `bar/` — `status.json` (shared daemon ↔ bar widget schema fixture).
- `ipc/` — JSONL request/response/event/hello/error line fixtures.
- `nexus/`, `trello/` — sample tracker payloads kept for the v1.1 module contract
  (`nexus/task_show.json`, `nexus/tasks_week.json`, `trello/{boards,lists,cards}.json`).

## Task → tests map

Status is **green** (all tests run by `cargo test --workspace`), **red skeleton**
(all tests are `#[ignore = "blocked by Tn"]`), or **mixed** (some green tests and
some red skeletons for the same task). All tasks in v1.0 are green; no ignored
skeletons remain anywhere in the workspace.

| Task | Title | Status | Test files | Key tests / fixtures | Spec |
|---|---|---|---|---|---|
| T1 | Workspace and hygiene | green | `hive-cli/tests/cli.rs`, `hive-daemon/tests/binary.rs`; all crates build/test | `version_and_help_exit_with_zero`, `hived_reports_version`, `hived_help_lists_options`, fmt/clippy/test commands in `test-foundation.sh` | §15, §17 |
| T2 | hive-core: domain, config, paths | green | `hive-core/tests/{config,domain,paths,scheduling,subs}.rs` | `defaults_match_spec_8_3`, `parses_partial_toml_over_defaults`, `rejects_secret_key_with_value`, `module_defaults_match_spec_8_3`, `project_round_trips_through_json`, `session_state_serde_is_lowercase`, `paths_honour_env_overrides` | §7, §8 |
| T4 | hive-store: SQLite schema and repositories | green | `hive-store/tests/{store,busy_retry,history,modules,upgrade}.rs` | `migrations_run_twice_idempotently`, `wal_is_enabled`, `projects_crud`, `sessions_crud_and_filters`, `events_are_stored_per_session`, `tracker_writes_transitions`, `two_connections_retry_instead_of_failing_on_busy`, `history_filters_ordering_round_trip_and_duplicates`, `upgrade_from_schema_v1_preserves_data_and_adds_module_tables` (shared with T24) | §8 |
| T5 | hive-ipc: daemon ↔ client protocol | green | `hive-ipc/tests/{methods,protocol,resync}.rs`, `hive-testkit/tests/fixtures.rs` | `methods_match_spec_section_6_1_exactly`, `event_names_match_spec_section_6_2_exactly`, `request_round_trips_as_one_line`, `crlf_is_accepted_when_reading`, `protocol_mismatch_is_refused`, `unknown_method_does_not_panic`, `seq_gap_requires_snapshot_resync`; `ipc/` fixtures | §6 |
| T6 | hive-daemon: `hived` | green | `hive-daemon/tests/{console_e2e,supervisor_console,session_methods,shutdown,binary,resume_flow}.rs` | `create_session_streams_banner_and_ephemeral_output_without_replay_pollution`, `argv_uses_config_defaults_request_overrides_and_initial_prompt`, `input_echo_resize_errors_and_messages_compatibility`, `session_exit_zero_becomes_stopped`, `session_nonzero_exit_becomes_error_with_last_error`, `abort_and_close_kill_process_group_and_mark_stopped`, `resume_respawns_with_same_session_id_and_stored_options`, `request_before_hello_is_rejected_and_hello_works`, `full_session_method_set_with_fake_console`, `sigterm_stops_pi_children_and_removes_socket`; `supervisor_console.rs` waiter/reader and fast-exit guards | §4, §5, §6, §14 |
| T7 | CLI `hive-cli` | green | `hive-cli/tests/cli.rs` | `status_json_reports_daemon_not_running`, `up_status_down_lifecycle`, `send_without_daemon_fails_with_code_one`, `focus_writes_focus_file_for_known_session`, `sessions_and_projects_json_reflect_daemon_data`, `events_without_daemon_fails_with_not_running`; fake-console daemon | §6, §11 |
| T8 | GUI skeleton (Iced window, projects, shortcuts, theme) | green | `hive-ui/tests/gui_smoke.rs`, `hive-ui/tests/projects.rs`, `hive-ui/tests/theme.rs`, `hive-ui/tests/ui_completeness.rs`, `hive-ui/tests/orca_style.rs` | `required_shortcuts_map_to_actions`, `headless_smoke_renders_nodes_without_window`, `empty_state_texts_are_non_empty_single_lines`, `scan_finds_git_repos_sorted`, `scan_ignores_non_repo_dirs_and_files`, `missing_project_is_invalid_and_missing_root_does_not_panic`, `add_and_remove_persist_in_memory`, `toggling_builtin_theme_changes_appearance_and_palette`, `toggling_omarchy_palette_stays_visible_and_toggles_back`, `load_from_explicit_palette_path_reads_omarchy_palette_and_falls_back`, `app_toggle_theme_changes_cached_theme`, `local_app_does_not_require_home_or_daemon_files`, `project_palette_filters_selects_and_closes_on_escape`, `empty_states_and_missing_pi_banner_render_headlessly`, Orca palette/token tests | §12 |
| T9 | Console session (replaces native chat) | green | `hive-ui/tests/console.rs`, `hive-ui/tests/client.rs`, `hive-ui/tests/app_daemon.rs`, `hive-ui/tests/app_resync.rs`, `hive-ui/tests/ui_completeness.rs` | `console_pane_replay_feed_dedupe_and_resize`, `encode_key_maps_printable_and_unicode_text`, `encode_key_maps_ctrl_and_alt_combinations`, `encode_key_maps_named_editing_and_navigation_keys`, `encode_key_maps_function_keys_f1_to_f12`, `encode_key_ignores_releases_modified_events_and_modifier_keys`, `grid_size_uses_cell_metrics_and_clamps`, `client_streams_console_output_and_controls_terminal`, `app_creates_console_session_attaches_and_sends_keyboard_input`, `window_resize_updates_console_parser_and_daemon_pty`, `resize_after_natural_exit_does_not_send_for_dead_console_or_set_error`, `app_without_daemon_opens_locally_with_status_line`, `failing_request_keeps_error_details_and_renders_headlessly`, `initial_connect_attaches_active_console_and_feeds_output_events`, `resync_resubscribes_from_snapshot_seq_and_reattaches_console`, `reconnect_reattaches_console_and_subscribes_after_snapshot_seq` | §3 UC-2, §5, §6, §12 |
| T10 | Multiple sessions per project | green | `hive-ui/tests/sessions.rs`, `hive-ui/tests/ui_state.rs`, `hive-ui/tests/session_tabs_view.rs`, `hive-ui/tests/ui_completeness.rs` | `three_sessions_in_same_project_live_at_once`, `switching_active_tab_updates_active_session`, `state_updates_change_badges`, `counts_match_running_waiting_error_and_queued_states`, `closed_tab_is_removed`, `reorder_places_saved_order_first_and_keeps_unknown_tabs_stable`, `status_badge_view_renders_all_variants`, `session_tabs_view_renders_open_tabs`, `sidebar_shows_grouped_project_sessions_and_activates_tabs`, `close_confirmation_covers_live_pi_states`; `ui_state.rs` daemon e2e: `tabs_order_active_and_stopped_tab_restore_after_gui_restart`, `closed_tab_is_not_restored_on_next_start`, `unknown_saved_ids_are_pruned_and_stale_active_falls_back`, `corrupt_or_future_version_state_falls_back_to_all_live_sessions`, `pre_connect_state_is_untouched_until_daemon_connects_then_restored`, `sessions_updated_and_state_events_leave_ui_state_byte_identical`, `local_app_never_writes_ui_state` | §3 UC-3, §7, §12 |
| T11 | History and resume | green | `hive-ui/tests/history_view.rs`, `hive-ui/tests/history_page.rs`, `hive-ui/tests/ui_completeness.rs`, `hive-daemon/tests/resume_flow.rs` | `filters_by_project_and_state_combine`, `search_narrows_by_title_preset_model_and_id`, `open_returns_summary_with_pi_session_file`, `missing_search_returns_empty_list_and_empty_text`, `upsert_replaces_existing_entry_without_duplicate`, `upsert_inserts_matching_entry_and_preserves_filters_and_search`, `upsert_orders_entries_by_updated_at_desc_then_id`, `history_page_renders_entries_and_empty_state`, `app_history_resumes_closed_session_with_console`, `opening_history_without_daemon_shows_status_line`, `close_then_resume_preserves_history_row_and_messages_compat`, `close_kill_then_immediate_resume_survives_stale_old_process_exit`, `resume_uses_stored_session_file_when_it_exists`, `resume_unknown_session_is_not_found` | §3 UC-7, §5, §6.1, §14 |
| T13 | Notifications and status file | green | `hive-daemon/tests/{notify,notify_daemon}.rs`, `hive-ui/tests/ui_focus.rs` | `dedup_suppresses_within_window_and_allows_after`, `focus_suppresses_notification_for_active_session`, `status_file_serializes_with_exact_spec_schema`, `status_fixture_deserializes_and_round_trips`, `write_status_file_is_atomic_and_leaves_no_temp_files`, `status_writer_throttles_and_replaces_content`, `exited_session_writes_status_json_with_stopped_state`, `stopped_notifies_when_unfocused_and_focus_suppresses_active_session`, `notify_test_writes_status_file`, `status_json_includes_subscriptions_from_agent_dir`, `crashed_console_session_appears_in_status_json_with_error_state`, `with_socket_reports_window_focus_and_active_session`, `app_new_writes_focus_to_env_state_dir`, `local_app_never_writes_focus_file`; `bar/status.json` fixture | §11 |
| T14 | Subscription status | green | `hive-core/tests/subs.rs`, `hive-daemon/tests/{subs_status,subs_daemon}.rs`, `hive-ui/tests/{subs_view,subs_page,subs_refresh}.rs` | `parse_model_cache_reads_fixture`, `load_from_agent_dir_reads_active_fallback_and_checked_at`, `parse_auth_check_maps_readiness_states`, `subscache_throttles_checks_to_ttl_and_refresh_bypasses_it`, `quota_log_keeps_errors_for_24_hours`, `subs_status_reports_active_fallback_and_provider_readiness`, `subs_status_missing_agent_dir_returns_nulls_and_unknown`, `subs_status_uses_pi_auth_check_for_provider_readiness`, `console_error_is_not_recorded_as_quota_error_or_subs_changed`, `view_shows_active_fallback_checked_at_and_badges`, `badges_render_all_four_readiness_labels`, `active_badge_is_red_on_quota_error_or_not_ready`, `missing_files_render_unknown_state_without_error`, `subs_page_renders_ready_red_and_unknown_views`, `local_mode_loads_fixtures_from_configured_agent_dir`, `local_mode_missing_agent_dir_is_unknown_without_panic`, `app_shows_daemon_subs_status_and_badges`, `app_subs_status_quota_error_turns_active_badge_red`, `app_subs_status_error_falls_back_to_local_data`, `open_subs_uses_cached_status_without_blocking_event_loop`, `refresh_subs_runs_forced_check_in_background_and_updates_view`, `refresh_subs_error_shows_readable_status_without_panic`; `subs/` fixtures | §3 UC-10, §10 |
| T20 | Parallel agents and subscriptions | green | `hive-core/tests/scheduling.rs`, `hive-daemon/tests/concurrency.rs` | core: `six_submissions_with_limit_three_start_three_and_queue_three`, `on_finished_starts_next_queued_request_in_fifo_order`, `override_is_respected_and_unavailable_override_is_queued`, `planner_and_reviewer_prefer_active`, `coders_distribute_active_and_fallback_per_documented_rule`, `fallback_unavailable_keeps_active`, `no_subscription_available_queues_request`, `on_finished_with_empty_queue_returns_none`, `is_active_tracks_slot_holders_only`, `set_max_concurrent_raising_limit_then_try_start_queued_starts_fifo_head`, `set_max_concurrent_lowering_keeps_active_and_queues_new_requests`, `set_max_concurrent_clamps_zero_and_reports_value`, `try_start_queued_returns_none_with_empty_queue_or_unavailable_subscription`, `new_clamps_zero_limit_to_one`; daemon: `concurrency_limit_queues_extra_sessions_and_starts_them_after_slot_frees`, `aborting_running_session_releases_slot_and_starts_queued`, `prompt_on_queued_or_stopped_session_is_rejected`, `resume_is_rejected_when_limit_is_full_and_succeeds_after_slot_frees`, `closing_queued_session_marks_stopped_and_never_spawns`, `settings_apply_raising_limit_starts_queued_sessions_without_restart`, `settings_apply_lowering_limit_keeps_running_sessions_and_queues_new_ones`, `settings_apply_rejects_zero_and_keeps_the_old_limit`, `settings_apply_with_empty_queue_is_a_noop`; scenario `slow_stream` | §3 UC-3, §10, §13 |
| T21 | Shell tab | green | `hive-term/tests/terminal.rs`, `hive-ui/tests/terminal_view.rs`, `hive-ui/tests/terminal_page.rs` | hive-term (real PTY on `libc::forkpty`): `echo_pwd_prints_project_path`, `output_markers_arrive_in_order`, `resize_before_and_after_output_succeeds`, `close_kills_shell_and_its_children`, `drop_kills_shell_process`, `two_panes_are_independent`; view model: `open_close_and_activate_update_state`, `closing_one_tab_keeps_the_other`, `tabs_remember_project_path_and_title`, `closing_last_tab_leaves_empty_state_text`; page: `terminal_page_strings_are_english`, `terminal_page_empty_state_renders_headlessly`, `terminal_page_live_pane_renders_and_receives_input`, `app_terminal_tab_open_submit_and_close` | §3 UC-9, §12 |
| T22 | Omarchy bar widget | green | `hive-cli/tests/bar_widget.rs`, `hive-daemon/tests/notify_daemon.rs` | `bar_status_fixture_has_fields_the_widget_needs`, `bar_widget_plugin_dir_and_manifest_exist`, `bar_widget_qml_reads_status_and_focuses_session`, `bar_widget_hides_when_daemon_is_absent`, `bar_widget_passes_omarchy_look_plugin_check` (skips when `omarchy` is absent), `bar_widget_handles_hostile_status_without_qml_errors` (text sanitisation, session-id allowlist, no AutoText), heartbeat: `status_json_heartbeat_advances_updated_at_without_state_change`; `bar/status.json` | §3 UC-8, §11 |
| T23 | Packaging | green | `hive-cli/tests/packaging.rs` | `systemd_unit_is_valid_and_has_no_secrets`, `desktop_entry_is_valid`, `icon_is_svg`, `pkgbuild_builds_and_packages_all_binaries`, `pkgbuild_passes_makepkg_printsrcinfo_when_available` (skips when `makepkg` is absent) | §4, §13, §17 |
| T24 | Release | green | `hive-cli/tests/release.rs`, `hive-store/tests/upgrade.rs` | `readme_documents_install_and_limitations`, `architecture_doc_is_present`, `adr_directory_has_at_least_one_record`, `changelog_mentions_release_version_and_date`, `ci_workflow_runs_fmt_clippy_tests_and_build`, `license_is_mit`; shared with T4: `upgrade_from_schema_v1_preserves_data_and_adds_module_tables` | §15, §17 |
| C1 | Console-only sessions (PTY, IPC, fake-console) | green | `hive-daemon/tests/{console_e2e,supervisor_console,program_status}.rs`, `hive-daemon/src/program_status.rs`, `hive-term/tests/console.rs`, `hive-ipc/tests/methods.rs`, `hive-cli/tests/doctor.rs` | `RawPty` raw ANSI/env/resize/exit/kill tests; `create_session_streams_banner_and_ephemeral_output_without_replay_pollution`, `argv_uses_config_defaults_request_overrides_and_initial_prompt`, `input_echo_resize_errors_and_messages_compatibility`, `session_exit_zero_becomes_stopped`, `session_nonzero_exit_becomes_error_with_last_error`, `abort_and_close_kill_process_group_and_mark_stopped`, `waiter_on_closed_stdio_does_not_block_snapshot_or_kill`, `rapid_exit_sessions_do_not_leak_slots_or_overwrite_terminal_state`; OSC 7501 parser unit tests in `src/program_status.rs`, `program_status_updates_state_events_and_status_file`, `late_program_status_after_close_or_abort_does_not_resurrect_terminal_state`; `sessions.terminal/input/resize`, `session.output` | §5, §6, §7.1 |
| C2 | Console GUI (vt100 canvas, keys, attach/resync) | green | `hive-ui/tests/{console,console_view,app_daemon,app_resync,client,history_page}.rs` | `console_pane_replay_feed_dedupe_and_resize`, `encode_key_*`, `grid_size_uses_cell_metrics_and_clamps`, `ansi_palette_matches_orca_cyberpunk_scarlet`, `console_view_renders_ansi_screen_headlessly`, `unattached_console_and_placeholder_render_hints_headlessly`, `app_creates_console_session_attaches_and_sends_keyboard_input`, `app_tab_badge_follows_console_program_status`, `window_resize_updates_console_parser_and_daemon_pty`, `resync_resubscribes_from_snapshot_seq_and_reattaches_console` | §5, §6, §7.1, §12 |
| C3 | Orca restyle and console palette polish | green | `hive-ui/tests/{orca_style,console_view}.rs`, `hive-ui/src/views/console.rs` unit tests | `orca_dark_palette_matches_reference`, `tokens_resolve_per_appearance`, `appearance_text_stays_legible_in_both_themes`, terminal constants `#101116`/`#00a2ff`/`#9dff00`, `default_cells_use_orca_terminal_colors` | §12 |
| C4 | 0.3.2 console scrollback, clipboard paste, GUI CPU | green | `hive-ui/tests/{console,console_view,clipboard,app_daemon,client,draw_bench}.rs`, `hive-ui/src/app.rs`, `vendor/iced_tiny_skia/src/text.rs` | Scrollback: `scrollback_moves_through_history_and_clamps`, `attach_replay_and_resize_reset_scrollback`, `feed_keeps_scrolled_history_anchored`, `alternate_screen_disables_scrollback`, `cursor_is_not_drawn_while_viewing_history_and_scroll_keeps_rendering`, `wheel_delta_converts_to_scroll_lines`, `console_scroll_messages_and_shift_keys_move_history_and_input_resets`; mouse reporting: `encode_mouse_wheel_sgr_reports_wheel_up_and_down`, `encode_mouse_wheel_default_encoding_is_x10_style`, `encode_mouse_wheel_utf8_encoding_uses_utf8_chars`, `encode_mouse_wheel_returns_none_without_mouse_mode`, `encode_mouse_wheel_clamps_out_of_grid_coordinates`, `encode_mouse_wheel_works_on_alternate_screen`, `wheel_without_mouse_tracking_publishes_console_scroll`, `wheel_with_mouse_tracking_publishes_cell_and_direction`, `console_mouse_wheel_reaches_pty_when_child_enables_mouse_reporting`, `wheel_with_mouse_tracking_on_dead_pane_publishes_console_scroll`; mouse selection: `selection_single_row_returns_selected_cells`, `selection_multi_row_includes_newline`, `selection_of_wrapped_line_has_no_extra_newline`, `selection_reversed_drag_normalizes`, `selection_single_cell_click_returns_none`, `selection_of_whitespace_cells_is_copied`, `selection_contains_is_inclusive_of_bounds`, `selection_clears_on_attach_replay_detach_and_resize`, `selection_while_scrolled_back_reads_displayed_history_rows`, `feed_clears_selection_when_screen_scrolls_or_rewrites_cells`, `feed_during_active_drag_keeps_selection_until_drag_ends`, `console_scroll_is_ignored_while_overlay_open`, `console_mouse_messages_are_ignored_and_selection_cleared_while_overlay_open`, `scrim_stack_still_dispatches_console_mouse_messages`, `cursor_moves_inside_same_cell_publish_one_selection_update`, `lost_release_resets_drag_on_cursor_leave_unfocus_and_missing_position`, `mouse_drag_publishes_selection_start_update_and_end`, `mouse_press_on_dead_or_disconnected_pane_publishes_nothing`, `selected_cells_paint_selection_background_without_touching_neighbours`, `console_selection_drag_reads_cells_and_clipboard_error_sets_status`; font alignment: `console_font_advance_matches_cell_grid_without_row_bleed`, `console_font_size_assumes_zero_point_six_em_cell_advance`, `mix_color_blends_channels_with_exact_integer_arithmetic`; clipboard: `clipboard.rs` (png/other image mime, text, empty, missing/failing/hanging `wl-paste`, unique `0600` files in `/tmp/hive-paste-*`, bracketed paste wrapper, image payload path + space), `bracketed_paste_wrapper_follows_vt100_screen_mode`, `paste_shortcut_detects_ctrl_v_and_ctrl_shift_v_only`, `clipboard_image_on_terminal_page_appends_path_and_ignores_text`, `clipboard_errors_are_reported_via_i18n_without_contents`, `clipboard_paste_text_reaches_console_and_ctrl_v_does_not_send_0x16`; CPU: `hidden_session_output_does_not_wake_or_queue_and_active_switch_works`, `hidden_session_output_does_not_tick_and_is_replayed_on_switch`, `tick_stream_coalesces_notify_bursts_into_bounded_ticks`, vendored `SwashCache` patch in `vendor/iced_tiny_skia/src/text.rs`, manual bench `draw_bench.rs` (`cargo test -p hive-ui --test draw_bench --release -- --ignored --nocapture`) | 0.3.2 plan |
| C5 | Auto session titles | green | `hive-daemon/src/titles.rs`, `hive-daemon/tests/session_titles.rs`, `hive-core/tests/domain.rs`, `hive-ui/src/history.rs`, `hive-ui/tests/app_daemon.rs`, `hive-ui/tests/history_view.rs`, `hive-testkit/tests/fake_console.rs` | `find_session_file_matches_exact_and_suffix_and_prefers_newest`, `find_session_file_prefers_most_recently_modified_match`, `first_user_text_skips_bad_and_empty_lines_and_joins_blocks`, `first_user_text_handles_string_content_and_partial_last_line`, `sanitize_generated_title_strips_prefix_quotes_and_punctuation`, `sanitize_generated_title_caps_at_64_chars_with_ellipsis`, `fallback_title_uses_first_line_strips_markers_and_caps_at_60`, `title_prompt_truncates_user_text_on_char_boundary`, `is_auto_session_title_matches_gui_placeholders_and_rejects_custom_titles`, `title_is_generated_from_first_user_message`, `custom_title_is_not_replaced`, `failed_generation_falls_back_to_first_message`, `resume_with_placeholder_title_generates_title`, `rename_during_generation_is_not_overwritten`, `queued_session_gets_title_when_it_starts`, `resume_uses_explicit_legacy_session_file_for_title`, `generated_title_updates_open_tab_header_and_history`, `upsert_replaces_existing_entry_without_duplicate`, `upsert_inserts_matching_entry_and_preserves_filters_and_search`, `upsert_orders_entries_by_updated_at_desc_then_id`, `print_mode_prints_default_title_without_banner`, `print_mode_prints_configured_title_and_records_argv`, `print_mode_can_fail_without_output`, `print_flag_after_double_dash_does_not_enter_print_mode`, `print_mode_delay_waits_before_printing` | §7.2, §12; ADR 0019 |
| T72 | Module contract and registry | green | `hive-mod-api/tests/contract.rs`, `hive-mod-demo/tests/demo.rs`, `hive-store/tests/modules.rs`, `hive-daemon/tests/{modules_host,modules_cache,modules_e2e}.rs` | contract/registry/idempotency: `module_id_validation`, `semver_validation`, `empty_registry_works`, `registry_register_get_and_enabled_order`, `configure_works_through_arc_dyn_module`, `action_spec_validation_enforces_write_confirmation_and_field_ids`, `registry_rejects_invalid_and_duplicates`, `idempotency_key_is_stable_and_distinct`, `idempotency_policy_mapping`; store: `migrations_v2_run_and_are_idempotent`, `modules_upsert_list_toggle_and_error`, `module_items_replace_and_fetched_at`, `module_actions_idempotency_updates_existing_row`, `module_actions_without_key_create_distinct_rows`, `module_actions_have_unique_idempotency_index`, `invalid_module_action_status_is_rejected`, `existing_tables_still_work_after_v2_migration`; host: `panicking_module_fetch_is_isolated_and_empty_registry_is_empty`, `hanging_module_fetch_times_out_within_deadline`, `unavailable_health_surfaces_in_module_list`, `panicking_describe_does_not_take_down_host`; cache: `refresh_stores_demo_items_and_items_reads_them_back`, `fresh_cache_skips_fetch_and_expired_cache_refetches`, `failing_module_returns_stale_cached_snapshot_and_reports_error`, `unknown_module_is_an_error`, `filtered_refresh_keeps_full_snapshot_and_filters_on_read`, `failed_refresh_stale_fallback_keeps_filter_applied`; IPC: `modules_list_items_item_and_configure_over_ipc`; `demo.rs` suite | §9.1, §9.2, §13, §14 |
| T73 | Demo module and universal source tab | green | `hive-mod-demo/tests/demo.rs`, `hive-daemon/tests/modules_e2e.rs`, `hive-ui/tests/{modules_view,modules_page}.rs` | `demo.rs` suite (`fetch_returns_all_fixture_items`, `fetch_query_filter_narrows_items`, `describe_known_item_has_three_actions`, `describe_unknown_item_is_not_found`, `all_write_actions_require_confirmation`, `dry_run_does_not_mutate_state`, `real_perform_updates_state_in_fetch_and_describe`, `demo_error_perform_fails`, `comment_requires_text`, `unknown_action_and_item_fail`, `configure_validates_items_per_refresh`, `health_is_ready`, `fixture_is_valid_json_with_twenty_entries`), `kernel_does_not_branch_on_demo_module_id`, `demo_module_items_contract`; UI: `demo_items_render_in_groups_and_preserve_order`, `filters_by_state_query_and_label`, `demo_error_item_and_truncated_marker`, `run_agent_prompt_contains_item_context`, `module_error_is_isolated_per_tab`, `empty_and_disabled_tabs_show_explanatory_text`, `item_row_exposes_module_action_specs`, `module_page_strings_are_english`, `module_view_renders_states_groups_actions_and_filters_headlessly`, `app_modules_tab_and_run_agent_flow`, `app_module_items_error_and_disabled_module_are_isolated`; `modules/demo_items.json` | §3 UC-5, §9.1, §9.3, §12 |
| T74 | Confirmed actions (shared policy) | green | `hive-daemon/tests/{modules_action_queue,modules_e2e}.rs`, `hive-ui/tests/{action_dialog,action_dialog_page}.rs` | queue: `rate_limit_pauses_after_sixty_actions_until_next_minute`, `rejected_action_is_skipped_and_never_calls_perform`, `dry_run_never_records_done_and_does_not_mutate_module_state`, `failed_perform_records_failed_with_reason`, `duplicate_idempotency_key_does_not_call_perform_twice`, `actions_execute_in_submit_order`, `duplicate_pending_key_is_enqueued_once_before_drain`, `derived_day_key_dedupes_same_day_and_rolls_over_next_day`; e2e: `modules_act_dry_run_errors_and_degradation`, `modules_act_rejects_payload_item_id_mismatch`, `successful_write_invalidates_module_items_cache`; view model: `comment_action_requires_text_and_validates`, `in_progress_action_has_no_fields`, `select_field_maps_selected_index_to_option_value`, `duration_field_validates_and_previews_minutes`, `dry_run_preview_shows_payload_and_never_becomes_done`, `confirm_from_editing_is_rejected`, `cancel_yields_cancelled_and_never_done`, `failed_result_yields_failed_with_reason`, `successful_result_yields_done_with_message`, `unknown_field_id_set_and_select_error`; page: `action_dialog_view_renders_fields_preview_and_states`, `app_action_dialog_dry_run_confirm_done_and_cancel_flow` | §3 UC-5, §9.2, §9.3 |
| — | Release packaging and updater | green | `hive-update/tests/update.rs`, `hive-cli/tests/update.rs`, `hive-ui/tests/{update_notice,update_install}.rs`, `hive-cli/tests/release_packaging.rs` | hive-update: `newer_release_is_available_and_request_headers_are_set`, `equal_and_older_releases_are_not_available`, `semver_comparison_handles_multi_digit_minor_versions`, `invalid_tag_broken_json_and_http_errors_are_reported`, `missing_tarball_or_sums_asset_is_an_error`, `successful_install_replaces_files_with_modes_and_skips_license`, `mismatch_and_missing_checksum_leave_prefix_untouched`, `permission_denied_is_reported_and_prefix_is_untouched`, `non_https_asset_url_is_rejected`, `traversal_and_absolute_entries_are_rejected_and_nothing_installed`, `symlink_and_missing_required_file_are_rejected`, `archive_exceeding_size_limit_is_rejected`, `user_layout_installs_into_share_systemd_and_rewrites_exec_lines`, `system_layout_writes_unit_to_lib_systemd_with_absolute_exec`, `prefix_with_space_produces_quoted_exec_lines`, `reinstall_replaces_changed_files_idempotently`, `missing_exec_line_fails_and_leaves_prefix_untouched`, `layout_for_prefix_matches_user_prefix_only`, `daemon_helpers_report_missing_socket`; CLI: `check_json_reports_available_update`, `check_text_reports_available_and_up_to_date`, `check_json_up_to_date_has_null_asset`, `update_installs_into_prefix_and_does_not_start_missing_daemon`, `update_default_install_is_user_local_and_never_runs_sudo`, `update_unwritable_prefix_exits_one_without_sudo`, `update_default_install_warns_about_shadowed_programs_in_path`, `update_restarts_running_daemon_with_new_binary`, `update_reports_already_up_to_date`, `update_accepts_prefix_equals_form`, `update_json_without_check_is_a_usage_error`, `apply_staged_option_is_rejected_as_unknown`, `update_download_failure_exits_one_and_leaves_prefix_untouched`, `unknown_flag_and_argument_exit_with_code_two`, `unreachable_api_exits_with_code_one`; GUI: `update_notice.rs` (7 tests); `update_install.rs` (10 tests): `successful_install_writes_user_layout_and_shows_restart_action`, `checksum_mismatch_reports_failure_and_esc_closes_dialog`, `duplicate_install_and_dismiss_are_ignored_while_installing`, `install_is_ignored_when_idle_or_up_to_date`, `install_with_socket_but_no_daemon_skips_restart_and_succeeds`, `settings_shows_install_and_retry_buttons_and_status_texts`, `check_updates_is_ignored_while_installing_and_install_still_succeeds`, `check_updates_is_ignored_while_installing_and_failure_keeps_message`, `install_without_user_prefix_fails_with_readable_message`, `new_update_messages_are_translated_in_both_languages`; packaging: `release_packaging_scripts_exist_are_executable_and_valid_bash`, `rpm_spec_exists_with_required_metadata`, `check_release_version_accepts_current_version_and_rejects_mismatches`, `release_notes_extracts_changelog_section_and_falls_back`, `package_tarball_creates_expected_layout_and_permissions`, `package_tarball_fails_with_code_one_when_input_is_missing`, `package_deb_reports_missing_dpkg_deb_clearly`, `package_rpm_reports_missing_rpmbuild_clearly`, `package_deb_builds_valid_package_when_dpkg_deb_is_available`, `package_rpm_builds_valid_package_when_rpmbuild_is_available`, `release_workflow_builds_all_artifacts_and_publishes_release` | §15, §17; ADR 0015, ADR 0018 |
| T78 | External module protocol and daemon loader | green | `hive-testkit/tests/fake_module.rs`, `hive-daemon/tests/{modules_external_host,modules_external_e2e}.rs`, `hive-core/tests/config.rs` | fake-module: `normal_mode_handshake_and_methods`, `crash_start_exits_with_code_three_without_hello`, `call_log_records_hello_and_methods`, `hello_modes_report_invalid_handshake_values`, `failure_flags_and_id_override`; config: `external_modules_default_to_empty`, `parses_external_modules_section`, `rejects_secret_key_inside_external_module_section`, `rejects_malformed_external_module_env_entries`, `rejects_secret_keys_in_external_module_env`; adapter (`modules_external_host.rs`): `external_module_full_flow_and_call_log`, `incompatible_api_version_fails_handshake_and_all_calls`, `invalid_handshake_version_and_wrong_id_are_reported`, `hanging_call_times_out_and_does_not_wedge_host`, `crashing_call_returns_error_and_next_call_respawns`, `unavailable_health_reason_is_surfaced`, `rejected_configure_maps_to_rejected_error`, `fetch_and_execute_module_errors_map_by_code`, `registry_from_config_registers_external_modules_and_warns_on_bad_ids`, `crash_start_handshake_failure_is_not_sticky_and_respawns`, `hang_start_times_out_and_next_call_respawns`, `hanging_module_respawns_after_timeout`, `large_stdin_write_to_hanging_module_respects_deadline_and_respawns`; daemon e2e (`modules_external_e2e.rs`): `external_module_happy_path_over_ipc`, `external_module_incompatible_api_version_degrades_only_itself`, `hanging_external_module_does_not_block_other_connections`, `crashing_external_module_isolated_and_respawned_lazily`, `disabled_external_module_is_never_spawned`, `crash_start_handshake_failure_is_not_sticky_and_retried`, `hang_start_handshake_times_out_and_next_call_respawns` | §9, ADR 0017, `docs/module-protocol.md` |

T25–T35 are v1.1 (`docs/plan-v1.1.md`) and are out of scope of this suite.

## Known gaps and deliberately deferred

- **Headless Iced rendering**: `hive-ui` depends on Iced 0.14 (`advanced`, `canvas`,
  `markdown`, `thread-pool`, `tiny-skia`, `wayland`). The headless tests in `gui_smoke.rs`,
  `console_view.rs`, `session_tabs_view.rs`, `history_page.rs`, `modules_page.rs`,
  `action_dialog_page.rs`, `terminal_page.rs`, `ui_completeness.rs` build the real view
  `Element`s and materialize the widget tree with `iced::advanced::widget::Tree::new`, without a
  window, compositor or GPU, then count nodes. The standalone app tests use `App::local(config)`,
  which builds a cached theme and never reads `$HOME`, Omarchy theme files or a daemon socket;
  the theme toggle only rebuilds the cached palette (no per-frame file reads). Limits: the tests
  do not call `layout`/`draw` and do not instantiate a renderer backend, so they verify the genuine
  widget tree and that views accept the models/fixtures, not pixel output, layout geometry,
  keyboard focus or real pointer input (shortcut and key events are fed as `Message::Keyboard`
  values directly); the live window event loop of the `hive` binary is covered only by manual
  runs.
- **Console reconnect/resync**: connecting or reconnecting reads `state.snapshot`, detaches all
  session consoles, subscribes from the snapshot `seq` and reattaches the active console through
  `sessions.terminal` (the 512 KiB replay ring covers missed output). A seq-gap resync follows the
  same path. `session.output` is ephemeral (no envelope `seq`, never replayed); duplicate chunks
  are filtered by the per-session output `seq` watermark. History for non-live sessions remains
  metadata-only in SQLite; resume starts the console with pi's session file.
- **Blocking daemon requests on the UI thread**: most of the GUI update loop uses the
  synchronous `hive-ui::client::DaemonClient` directly (connect, `projects.*`,
  `sessions.*`, `state.snapshot`, etc., each with a 10 s socket timeout), so a slow
  or wedged daemon blocks the Iced update/tick while such a request is in flight.
  Event draining is non-blocking: a background reader thread wakes the UI tick
  immediately through a condvar (`Wake::notify`) so queued daemon events are drained
  without waiting for the next tick, and the 50 ms tick timeout is only a fallback
  poll for reconnect checks. Console keyboard input is sent by a background pump
  thread (its own connection) with per-session coalescing of queued keystrokes, so the
  UI thread only enqueues jobs and never blocks on `sessions.input`; pump errors are
  drained on the tick and shown through the usual error path. Failed reconnects are
  throttled to one attempt per second, and subscriptions loading/Refresh runs on a
  short-lived background thread whose result is drained on the tick (so the UI never
  waits for `subs.status`). Other requests are not yet offloaded to a worker. This is
  a known M2 limitation to revisit together with the v1.1 stability work.
- **Desktop notifications are best-effort**: `hived` calls `notify-rust`, but tests run
  without a desktop notification daemon, so delivery failures are ignored. The daemon tests
  observe the `logs/hived.log` notification lines (`notification <state> session=<id>` and the
  `notify.test` line) and the `status.json` write, not an actual desktop popup. `notify.test`
  also ignores delivery errors.
- **Subscription auth checks can be slow and are throttled**: `subs.status` may run
  `<pi_bin> auth check --provider <p> --json` for the active and fallback providers, each
  bounded by a 3 s timeout, so a slow/absent `pi` can delay one daemon response by up to ~3 s
  per provider (up to ~6 s total on a cold/expired cache). Results are cached per provider for
  60 s unless `refresh: true` is passed; `refresh` bypasses the throttle. Opening the GUI
  subscriptions page requests `subs.status` with `refresh: false` (cached readiness) on a
  short-lived background thread; the explicit Refresh button requests `refresh: true` on the
  same kind of background thread and shows a Refreshing indicator until the tick drains the
  result, so the Iced event loop never blocks on auth checks. Errors from the background thread
  become readable one-line status lines and fall back to local subscription files. Concurrent
  `subs.status` calls clone the cache and the last write wins, which is acceptable for this
  display-only cache. The daemon maps spawn failures, timeouts and non-zero exits to `unknown`
  with a reason.
- **`subs.status` has an extra `quota_errors` field**: besides the spec-documented keys
  (`active`, `fallback`, `checked_at`, `providers`), the daemon response includes
  `quota_errors` (errors from the in-memory 24 h quota log). The GUI uses it to turn the
  active badge red after a quota/balance error; the daemon also publishes `subs.changed` when
  such an error is recorded.

- **Quota log residuals**: the console supervisor does not parse provider output, so
  automatic quota-log recording from RPC events is gone;
  `QuotaLog` keeps a `Vec` filtered to the 24 h window on read but never pruned on write, and
  `ended_sessions` applies its TTL only on insert (plus a size cap), not on read.
- **Daemon focus/worker residuals**: `refresh_ui_focus` performs synchronous file reads
  (`state_dir/focus.json` / `state_dir/focus`) on each state transition on the tokio
  actor; the background status worker is joined in `shutdown_worker` without a timeout.
- **Background subscriptions result draining can touch a status line off-page**: the
  tick drains background `subs.status` results regardless of the active page, and on
  success may clear a stale error status or on failure record an error line even while
  the user is no longer on the Subs page.
- **Focus contract is file-based**: the GUI atomically writes `state_dir/focus.json`
  (`{"focused": bool, "session": string|null}`) on window-focus and active-tab changes and
  the daemon reads it before each state transition; the legacy `state_dir/focus` session-id
  file is still accepted as a fallback (treated as unfocused with that active session).
  Write errors are ignored, `App::local` never writes the file, and there is no IPC focus
  method; a stale file only affects notification suppression.

- **Module host/action residuals**: every module call runs on a fresh thread
  (`hive-mod-<id>`) with a hard timeout; a module that hangs past the deadline is
  abandoned rather than killed, so threads can accumulate for an always-hanging module.
  `modules.configure` validates the module's own config but does not reject secret-like
  keys the way general config validation does, and the GUI has no configure screen in v1.
  Cancelling an action dialog while it is in `Submitting` marks the dialog `Cancelled`;
  an already-sent `modules.act` request still completes on the daemon and its late result
  is ignored by request id in the UI.
- **Subscription routing is metadata only in v1 (M5)**: the daemon picks `active`/`fallback`
  for role/subscription routing (and honours the manual `subscription` override on
  `sessions.create`) but never switches models automatically (spec §10); the choice is
  recorded in the scheduler and the session row only. Availability defaults to available for
  every subscription and is treated as unavailable only when the subscription is positively
  known from `~/.pi/agent` and has a recent quota error in `QuotaLog`, so a missing or unknown
  subscription file never blocks sessions; when neither subscription is available the request is
  queued rather than failed.
- **Concurrency residuals (M5)**: slot release is centralized in `publish_state` on terminal
  state transitions, so an abort, a prompt error, a pi crash or a close frees the slot and starts
  the next queued session. `sessions.prompt` on a session that is still `queued` is refused with
  "queued and has not started yet" (it has no live pi process), and `sessions.resume` of a
  `queued` session clears its pending queue bookkeeping before checking the concurrency limit, so
  if the limit is still full the resume returns an error while the stored row remains `queued`
  but is no longer in the queue. `sessions.list` still returns queued rows (including with the
  `state: "queued"` filter) because they are ordinary store rows.
- **Console-only mode removes RPC features**: the `hive-pi` crate, `pi --mode rpc`, native chat,
  extension-UI dialogs/`sessions.ui_response`, model/thinking pickers, pipeline stepper/verdict and
  hive-side orchestration are gone (ADR 0014). `sessions.prompt/steer/follow_up` append `\r` to
  the PTY for compatibility; `sessions.messages` returns empty. A live console session starts
  `starting -> running` and then follows pi's OSC 7501 program status updates to `idle`/
  `waiting_user` (and back to `running`); `stopped`/`error` are the terminal states (plus
  `queued`/`interrupted`). `done` and `compacting` remain in the enum but are not produced by the
  console supervisor (a finished run is `waiting_user`; older pi without OSC 7501 leaves the
  session in `running`).
- **Console scrollback and clipboard paste (0.3.2)**: the console keeps 2000 lines of `vt100`
  scrollback (Reset on re-attach/resize, disabled in the alternate screen, capped by the pane
  capacity); the mouse wheel and `Shift+PageUp/PageDown/Home/End` scroll it and the shortcuts
  never reach the PTY. When the child application enables mouse reporting (SGR/xterm mouse
  modes, e.g. `pi` in fullscreen mode), the wheel is instead forwarded to the PTY as a mouse
  report (`encode_mouse_wheel`; SGR `\x1b[<64;x;yM` for up, `65` for down) and local
  scrollback stays put. Clipboard reads shell out to `wl-paste` on a background thread with a 3 s
  timeout (`HIVE_WL_PASTE` overrides the binary) — no Wayland clipboard protocol is spoken
  in-process, so there is no clipboard on non-Wayland sessions. Pasted images are written to
  private `0600` files under `/tmp` (`hive-paste-<timestamp>-<pid>.<ext>`) and never deleted by
  hive; only the path is inserted into the console, and clipboard errors show a localized status
  line without revealing clipboard contents. The vendored `iced_tiny_skia` `SwashCache` patch is
  local (like the shadow-clipping fix) and must be kept in mind when re-vendoring.
- **Console mouse selection, clipboard write and font alignment (0.4.1)**: dragging the
  mouse over the console selects cells (wrapped rows joined, reversed drags normalized,
  selections while scrolled back read the displayed history rows, cleared on
  attach/replay/detach/resize) and the text is copied automatically on release through
  `wl-copy` (`HIVE_WL_COPY` overrides the binary, same 3 s timeout as `wl-paste`). The
  console font size is pinned to 13.3333 px so the shaped advance matches `CELL_WIDTH`
  (8.0 px), keeping text and cursor on the cell grid.
- **Console mouse selection robustness (0.4.2)**: console mouse selection and wheel
  messages are ignored while a modal overlay is open (the scrim swallows the pointer) and
  an open overlay clears the selection; a selection drag survives live output and is
  cleared by output arriving outside a drag; the selection highlight is tinted over cells
  with their own background; the drag resets on focus loss, cursor leave or a missing
  pointer position and dedupes moves inside one cell; whitespace-only selections are
  copied and clamped endpoints re-normalized; `wl-copy` writes are serialized and bounded
  by the real clipboard timeout.
- **Console terminal snapshot on re-attach (0.4.7)**: `sessions.terminal` returns a
  synthesized terminal state instead of a raw 512 KiB output-ring tail — alternate screen
  `ESC[?1049h` + `state_formatted()`, primary screen `input_mode_formatted()` + ring tail —
  so a client that re-attaches to a running session (tab switch, window reopen, update)
  restores the full screen and the child's terminal modes, including mouse reporting
  (wheel scrolling in the `pi` console keeps working after a re-attach).
- **Hidden session output and tick coalescing (0.3.2)**: `session.output` events of inactive
  sessions are dropped in the daemon event reader (they neither queue nor wake the UI) and
  inactive consoles detach, replaying the daemon's 512 KiB ring on switch; `state.snapshot` and
  all non-output events still flow. UI ticks triggered by notifications are coalesced to at
  most one per 33 ms, so the first event after idle is immediate and a burst renders one frame.
- **PTY backends**: `hive-term` uses `libc::forkpty` instead of `iced_term` (see
  `docs/adr/0010-terminal-backend-forkpty.md`). Session consoles use `RawPty` (raw bytes, 512 KiB
  daemon ring) with the GUI `vt100` parser/canvas in the Orca terminal palette; tests cover
  output/input/resize/exit/kill and headless widget trees, not pixel rendering. The shell tab
  still uses the minimal plain-text `TerminalPane` (bounded 64 KiB buffer, ANSI stripped, no
  cursor addressing/scrollback/alternate screen), so full-screen shell programs may render
  imperfectly.
- **Bar widget status path is a fixed XDG default (M6/T22)**: `BarWidget.qml` reads
  `$XDG_STATE_HOME/hive/status.json` (falling back to `$HOME/.local/state/hive/status.json`)
  by default and does not read `[bar].status_file` from `config.toml`; a custom status
  path requires overriding the QML `statusFile` property (tests use this override). The
  widget polls every 2 s and hides itself when the snapshot is missing or older than 10 s;
  the daemon heartbeats `status.json` every 5 s so a live daemon stays visible.
- **External tool checks**: `bar_widget_passes_omarchy_look_plugin_check`,
  `bar_widget_handles_hostile_status_without_qml_errors` and
  `pkgbuild_passes_makepkg_printsrcinfo_when_available` skip their external command
  assertion when `omarchy` / `makepkg` is not installed, so the suite still passes on
  minimal machines.
- **Diagnostics and acceptance automation**: `hive-cli doctor` is implemented (spec §17.4
  criterion closed) with read-only database inspection and redacted config errors, covered by
  `crates/hive-cli/tests/doctor.rs`. `scripts/install-check.sh` automates the packaging and
  staged-runtime check, `scripts/demo-scenario.sh` automates the spec §17.1 phases headlessly with
  fake-console (console/shell phases delegate to focused cargo tests), and `scripts/soak.sh
  --fast` automates the 5-minute T27/§17.2 acceptance soak. Remaining manual checks: the default
  2-hour, 8-session soak from spec §13/§15 (not part of `cargo test`; `scripts/soak.sh` with no
  options is the assisted run — it fails on `error`/`interrupted` sessions, daemon
  death/unresponsiveness or peak RSS above 300 MB; `--seconds N`, `--sessions N`,
  `--scenario NAME` and `HIVE_SOAK_NO_BUILD`/`HIVE_BIN_DIR` shorten or reuse binaries),
  real-GUI window/desktop interactions (the headless Iced and fake-console tests do not open a
  window or desktop notification daemon), and the real-pi smoke checklist (spec §15).
  `crates/hive-cli/tests/{soak,install_check,demo_scenario}.rs` pin the script contracts and run
  fast smokes (3 s soak, `--skip-cargo-tests` demo) when the helper binaries are built next to
  `hive-cli`.
- **Release packaging and updater residuals**: the release `.deb`/`.rpm`/tarball use portable
  binaries built on Ubuntu 22.04 and require glibc >= 2.35; the Arch package is built from source
  in CI. `SHA256SUMS` is the only integrity mechanism (no GPG signature), the updater installs
  the tarball only (no package manager integration, so an explicit system-wide update on Arch
  diverges from pacman's database), needs no root by default (non-root installs into `~/.local`
  with the user layout; release packages and root/`--prefix /usr` still install under `/usr`) and
  restarts a running `hived`; the GUI checks for updates at startup and in Settings and installs,
  retries and restarts itself. Residuals: there is no automatic update at startup and no
  automatic rollback (reinstall the previous package/tarball by hand); `~/.local/bin` must
  precede `/usr/bin` in `PATH`, otherwise a legacy `/usr/bin` install shadows the user-local
  binaries (the CLI prints a shadow note); the GitHub API is rate-limited without a token (use
  `HIVE_UPDATE_API_BASE` for a mirror/mock). `package_deb_builds_valid_package_when_dpkg_deb_is_available`
  and `package_rpm_builds_valid_package_when_rpmbuild_is_available` skip their external tool
  assertions when `dpkg-deb`/`rpmbuild` is absent.
- **Real pi smoke tests**: creating a session, typing/answering in the `pi` TUI console,
  stopping and resuming against the real `pi` are a manual checklist before release (spec §15);
  all automated integration tests use fake-console.
- **Tracker modules Nexus/Trello**: only fixture payloads (`fixtures/nexus/`,
  `fixtures/trello/`) exist in v1; the external module protocol and daemon loader (T78,
  `docs/module-protocol.md`) are implemented with the `fake-module` fixture, while the real
  Nexus/Trello module processes are v1.1 T79–T81 (ADR 0017); the static-crate tasks T75–T77
  were cancelled on 2026-12-28.
- **T25–T35** are v1.1 and intentionally have no skeletons in this suite until that
  plan is started.

## Adding a test for a new task

1. Create or append the test in the owning crate's `tests/` directory, or in the
   crate that owns the contract (see the layers table above).
2. Add the API surface in the owning crate with a stub containing
   `todo!("Tn: ...")` (or a minimal placeholder) so the workspace still compiles.
3. Mark the test:
   ```rust
   #[test]
   #[ignore = "blocked by Tn"]
   ```
   Keep the test body asserting the real spec behaviour so it turns green unchanged
   when the stub is implemented.
4. If the test needs a new fake-console behaviour or JSON fixture, extend
   `crates/hive-testkit/src/bin/fake-console.rs` / add fixtures under
   `crates/hive-testkit/fixtures/` and expose/use them via `hive-testkit` helpers.
5. Update the task → tests table in this file. If the task id is new, add it to the
   `tasks` list at the top of `scripts/test-spec.sh` so the per-task summary groups
   its tests correctly.
6. Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace` and `scripts/test-spec.sh`.
