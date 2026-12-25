# Testing

hive has one Cargo test suite. v1.0 (M0–M6: T1–T24 and T72–T74) is implemented and
all specification skeletons have been promoted, so no `#[ignore = "blocked by Tn"]`
skeletons remain anywhere in the workspace: `cargo test --workspace` runs the whole
suite with 0 ignored tests. The skeleton convention below is kept for future tasks.

## Running tests

```bash
scripts/test-foundation.sh              # fmt + clippy + tests (CI gate)
cargo test --workspace                  # the whole suite; no ignored skeletons remain
scripts/test-spec.sh                    # per-task skeleton summary; 0/0 for all tasks, ALWAYS exits 0
cargo test -p hive-ui -- --ignored      # no ignored tests in v1.0 (kept for future tasks)
cargo test -p hive-daemon -- --ignored
cargo test close_then_resume_preserves_history_and_messages
cargo test -p hive-pi resume -- --list  # list tests in one binary
```

- `scripts/test-foundation.sh` runs `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
  It must stay green at every commit.
- `cargo test --workspace` runs the whole suite (0 ignored in v1.0); the exact test
  count changes over time, so do not hard-code expectations in docs or CI.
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
  `hived` in a temp sandbox with fake-pi, keeps sessions prompting until the deadline and
  checks responsiveness, session errors and peak daemon RSS (`<= 300 MB`). Defaults are
  7200 s (2 hours) and 8 sessions; `--fast` selects the 300 s T27 acceptance run.
  `HIVE_SOAK_NO_BUILD=1` skips `cargo build` and `HIVE_BIN_DIR` points at existing
  `hived`/`hive-cli`/`fake-pi` binaries. Contract and 3 s smoke tests live in
  `crates/hive-cli/tests/soak.rs`.
- `scripts/install-check.sh [--package PATH|--skip-package]` — builds the Arch package
  with `makepkg`, extracts it into a temporary staging root, checks layout and optional
  `desktop-file-validate`/`systemd-analyze` validators, then runs the staged `hived` in a
  hermetic sandbox through `hive-cli up`, `doctor --json`, `status --json` and `down`.
  `HIVE_INSTALL_CHECK_SKIP_PACKAGE=1` with `HIVE_INSTALL_CHECK_PKG=<path>` reuses a
  prebuilt package. Contract tests live in `crates/hive-cli/tests/install_check.rs`.
- `scripts/demo-scenario.sh [--skip-cargo-tests]` — headless walkthrough of the spec §17.1
  demo phases (install sanity/doctor, project and session, agent question, stop, history
  and resume, demo module action, pipeline, shell tab, bar status/focus, shutdown) in
  hermetic sandboxes with fake-pi, printing PASS/FAIL per step and `RESULT: PASS|FAIL`.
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
#[ignore = "blocked by T18"]
fn pipeline_fixture_yields_two_done_steps_and_approve_verdict() {
    // calls hive-pi / hive-daemon / hive-ui APIs and asserts the spec behaviour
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
`close_then_resume_preserves_history_and_messages`, `confirm_ui_request_waits_for_answer_and_finishes_done`,
`status_file_serializes_with_exact_spec_schema`, `license_is_mit`,
`upgrade_from_schema_v1_preserves_data_and_adds_module_tables` and
`kernel_does_not_branch_on_demo_module_id`). M2 (T8–T11), M3 (T12–T14), M4
(T72–T74), M5 (T18–T20) and M6 (T21–T24) are implemented and all of their skeleton
tests were promoted to the green suite unchanged (`scripts/test-spec.sh` shows
passed=0 failed=0 for every task T8–T14, T18–T24 and T72–T74, i.e. no ignored
tests remain for any task); M5 was promoted alongside M4 and M6 completed the
v1.0 list. No task is red or mixed in the table below.

## Test layers

| Layer | Crates / files | What it covers |
|---|---|---|
| Unit and contract | `hive-core/tests/{config,domain,paths,orchestrator,scheduling,subs}.rs`, `hive-ipc/tests/{methods,protocol,resync}.rs`, `hive-mod-api/tests/contract.rs`, `hive-mod-demo/tests/demo.rs`, `hive-testkit/tests/{fake_pi,fixtures}.rs` | Config defaults/parsing and secret rejection, domain serde, XDG paths, IPC method/event names and round-trips, resync on seq gap, module contract/registry/idempotency, demo module fixture behaviour, fake-pi and fixture contracts |
| Store | `hive-store/tests/{store,busy_retry,history,modules,upgrade}.rs` | SQLite schema, idempotent migrations (WAL), CRUD/filters/history ordering, busy retry, module tables and idempotency index, v1→v2 upgrade preserving rows |
| fake-pi transport/client | `hive-pi/tests/{client,frame_reader,state_machine,pipeline_inside,resume,ui_bridge}.rs` | JSONL framing (partial lines, CRLF), RPC commands, id correlation, stream end on crash, state mapping and quota errors, extension-UI request classification, FIFO dialog queue, timeout expiry and auto-trust-safe policy |
| Daemon e2e over the unix socket | `hive-daemon/tests/*.rs` | Real `hived` listening on a temp unix socket with `DaemonOptions.pi_bin = fake-pi` and `DaemonOptions.pi_extra_args = --scenario <path>`. In-process tests use `hive_testkit::SandboxEnv`, which points all four `HIVE_*_DIR` variables as well as `HOME` and `XDG_*` (`XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_RUNTIME_DIR`) at a temp sandbox and serializes env mutation. Covers handshake, session lifecycle, events, shutdown/SIGTERM child cleanup, concurrency, resume, UI flow, plus M3 layers: notifier/status file (`notify.rs`, `notify_daemon.rs`), daemon notification lines and focus-file suppression (`notify_daemon.rs`), auth-check subprocess tests with fake executable shell scripts (`subs_daemon.rs`), `subs.status` readiness and `subs.changed` quota errors (`subs_status.rs`, `subs_daemon.rs`), and daemon-side UI bridge flows (`ui_flow.rs`, `ui_bridge_flow.rs`); M4 layers: host isolation/timeout/panic (`modules_host.rs`), cache TTL/stale fallback and filter-on-read (`modules_cache.rs`), action queue/rate limit/idempotency/audit (`modules_action_queue.rs`), and demo module IPC/e2e (`modules_e2e.rs`); M5 layers: fake-pi orchestration through `run_orchestration` (`orchestrator.rs`) and concurrency queue/limit/abort/prompt/resume/close-queued (`concurrency.rs`); M6 layer: the 5 s `status.json` heartbeat (`notify_daemon.rs`) |
| CLI and acceptance scripts | `hive-cli/tests/{cli,doctor,bar_widget,packaging,release,soak,install_check,demo_scenario}.rs` | `hive-cli` binaries and shell-level lifecycle; `hive-cli doctor [--json]` read-only diagnostics over `version`, `paths`, `config`, `socket`, `database`, `pi`, `subs`, `modules` and `trackers` (fresh sandbox, invalid config/secret rejection with redacted TOML values, corrupted database, socket permissions, read-only database inspection that leaves a healthy DB byte-identical and fails future schema versions, bounded `pi --version` probe with a hanging child process group, live fake-pi lifecycle); text output is `[ok|warn|fail] <name>: <detail>` plus a summary line, `--json` is `{ok, checks: [{name, status, detail}], summary: {ok, warn, fail}}`, and it exits 0 unless any check fails (warnings keep exit 0) in `doctor.rs`; bar widget QML/manifest contract, hidden-when-absent and hostile-status sanitisation; packaging files (systemd user unit, desktop entry, icon, PKGBUILD); release deliverables, CI and license contracts; script contracts and fast smokes for `scripts/soak.sh`, `scripts/install-check.sh` and `scripts/demo-scenario.sh` (all green in v1.0) |
| UI view models and Iced views | `hive-ui/tests/*.rs` | Pure view-model tests (projects, sessions, chat, history, prompt dialogs, modules, action dialogs, pipeline, subs, terminal tabs, streaming semantics in `chat_stream.rs`, cached theme in `theme.rs`, seq-gap resync in `app_resync.rs`) plus Iced 0.14 headless render tests (`gui_smoke.rs`, `chat_view.rs`, `session_tabs_view.rs`, `history_page.rs`, `modules_page.rs`, `action_dialog_page.rs`, `terminal_page.rs`, `ui_completeness.rs`) that build the real view `Element`s and materialize the widget tree with `iced::advanced::widget::Tree::new` (tiny-skia renderer features, no window or GPU; `App::local` requires no HOME, theme file or daemon), and daemon integration tests over the unix socket (`client.rs`, `app_daemon.rs`, `history_page.rs`, `ui_dialog.rs`, `subs_refresh.rs`, `ui_fire_and_forget.rs`, `modules_page.rs`, `action_dialog_page.rs`) against fake-pi or minimal stub servers with `SandboxEnv`. M3 adds UI dialog tests (`prompt_dialog.rs` view model, `ui_dialog.rs` headless render + daemon round-trip), fire-and-forget extension UI tests (`ui_fire_and_forget.rs`), subscriptions view/page tests (`subs_view.rs`, `subs_page.rs`, `subs_refresh.rs`, including local-mode fixture loading, quota red badge, and background Refresh), and focus-file tests (`ui_focus.rs`). M4 adds source-module view-model/page tests (`modules_view.rs`, `modules_page.rs`: grouping, filters, error isolation, Run agent, English page strings) and action dialog tests (`action_dialog.rs`, `action_dialog_page.rs`: field validation, dry-run preview, confirm/cancel). M5 adds pipeline view-model tests (`pipeline_view.rs`: stepper steps, approve/request-changes verdict highlighting) and headless render tests (`pipeline_page.rs`: stepper and verdict banner fixtures, empty run, English strings). M6 adds terminal view-model/page tests (`terminal_view.rs`: tab open/activate/close, per-tab project path and title, empty-state text; `terminal_page.rs`: English strings, empty state, live PTY pane output/input, app terminal tab open/submit/close independent of session tabs) |
| Terminal | `hive-term/tests/terminal.rs` | Real Linux PTY via `libc::forkpty` (6 tests): `echo_pwd_prints_project_path`, `output_markers_arrive_in_order`, `resize_before_and_after_output_succeeds`, `close_kills_shell_and_its_children`, `drop_kills_shell_process`, `two_panes_are_independent`; plain-text ANSI-stripped screen buffer (not a full terminal emulator, ADR 0010) |
| Shared fixtures and fake-pi | `crates/hive-testkit/` | `fixtures/` tree, the fake-pi binary/scenario runner and the `SandboxEnv` XDG/env isolation guard used by in-process daemon tests |

### Sandbox helper (`hive_testkit::SandboxEnv`)

In-process daemon tests and `hive-daemon/tests/shutdown.rs` construct `SandboxEnv::new()`, which creates a temporary `config/`, `data/`, `state/` and `run/` tree, sets `HIVE_CONFIG_DIR`, `HIVE_DATA_DIR`, `HIVE_STATE_DIR` and `HIVE_RUNTIME_DIR` to it, and also points `HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_RUNTIME_DIR` into the sandbox so `App::new` resolves the Omarchy palette path inside the sandbox instead of the real HOME; it holds a process-wide lock until drop while restoring the previous env values. Tests pass `env.socket_file()` / `env.db_file()` in `DaemonOptions` (or as `hived` CLI arguments) so no test reads `~/.config/hive/config.toml` or writes under the real HOME. `hive-cli/tests/cli.rs` sets the same variables per `Command` for its child processes. The standalone headless UI tests bypass the environment entirely: they build the app with `App::local(config)` (built-in cached theme, no config/theme reads, no daemon connection), and `theme.rs` verifies that `App::local` works with a temporary `HOME` (guarded by a drop guard and mutex) and that `ThemeState::load_from(path)` / `load_omarchy_palette(path)` read an explicit palette file with a safe fallback; only the daemon-backed `client.rs`, `app_daemon.rs` and `history_page.rs` tests use `SandboxEnv` and a fake daemon socket, while `app_resync.rs` speaks the protocol to a minimal in-process fake unix-socket server.

### Fixture layout (`crates/hive-testkit/fixtures`)

- `pi/` — pi event streams (`basic_run`, `slow_stream`, `tool_run`, `ask_user`, `quota_error`,
  `compaction_retry`, `inline_code`, `queue_update`, `pipeline_inside`,
  `pipeline_request_changes`, `plan_three_tasks`, `review_approve`,
  `review_request_changes`, `get_state_response`, `unknown_event`).
- `scenarios/` — fake-pi scenarios driven via `--scenario`: `basic_run`, `ask_user`,
  `ask_user_select`, `ask_user_timeout`, `ui_notify`, `crash`, `slow_stream`,
  `quota_error`, `generic_provider_error`, `echo_state`, `session_history`,
  `ui_two_requests`, `review_approve`, `review_request_changes`, `resume_race` (detached holder delays old-pipe EOF after SIGKILL).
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
| T2 | hive-core: domain, config, paths | green | `hive-core/tests/{config,domain,paths,orchestrator,scheduling,subs}.rs` | `defaults_match_spec_8_3`, `parses_partial_toml_over_defaults`, `rejects_secret_key_with_value`, `module_defaults_match_spec_8_3`, `project_round_trips_through_json`, `session_state_serde_is_lowercase`, `paths_honour_env_overrides` | §7, §8 |
| T3 | hive-pi: transport and RPC protocol | green | `hive-pi/tests/{client,frame_reader,state_machine,pipeline_inside,resume,ui_bridge}.rs`, `hive-testkit/tests/{fake_pi,fixtures}.rs` | `prompt_streams_events_and_get_state_answers`, `responses_are_correlated_by_id`, `provider_error_is_reported_with_reason`, `crash_ends_the_stream`, `spawn_arguments_follow_spec`, `reads_partial_lines_and_tolerates_crlf`, `prompt_to_agent_settled_yields_done_state`, `provider_quota_error_becomes_error_with_reason`; `pi/` fixtures | §5.1–5.5 |
| T4 | hive-store: SQLite schema and repositories | green | `hive-store/tests/{store,busy_retry,history,modules,upgrade}.rs` | `migrations_run_twice_idempotently`, `wal_is_enabled`, `projects_crud`, `sessions_crud_and_filters`, `events_are_stored_per_session`, `tracker_writes_transitions`, `two_connections_retry_instead_of_failing_on_busy`, `history_filters_ordering_round_trip_and_duplicates`, `upgrade_from_schema_v1_preserves_data_and_adds_module_tables` (shared with T24) | §8 |
| T5 | hive-ipc: daemon ↔ client protocol | green | `hive-ipc/tests/{methods,protocol,resync}.rs`, `hive-testkit/tests/fixtures.rs` | `methods_match_spec_section_6_1_exactly`, `event_names_match_spec_section_6_2_exactly`, `request_round_trips_as_one_line`, `crlf_is_accepted_when_reading`, `protocol_mismatch_is_refused`, `unknown_method_does_not_panic`, `seq_gap_requires_snapshot_resync`; `ipc/` fixtures | §6 |
| T6 | hive-daemon: `hived` | green | `hive-daemon/tests/{e2e_fake_pi,session_methods,shutdown,binary,resume_flow}.rs` | `creates_session_over_unix_socket_and_streams_events`, `request_before_hello_is_rejected_and_hello_works`, `full_session_method_set_with_fake_pi`, `sigterm_stops_pi_children_and_removes_socket`, `resume_unknown_session_is_not_found`; scenarios `basic_run`, `slow_stream` | §4, §6, §14 |
| T7 | CLI `hive-cli` | green | `hive-cli/tests/cli.rs` | `status_json_reports_daemon_not_running`, `up_status_down_lifecycle`, `send_without_daemon_fails_with_code_one`, `focus_writes_focus_file_for_known_session`, `sessions_and_projects_json_reflect_daemon_data`, `events_without_daemon_fails_with_not_running`; scenario `basic_run` | §6, §11 |
| T8 | GUI skeleton (Iced window, projects, shortcuts, theme) | green | `hive-ui/tests/gui_smoke.rs`, `hive-ui/tests/projects.rs`, `hive-ui/tests/theme.rs`, `hive-ui/tests/ui_completeness.rs` | `required_shortcuts_map_to_actions`, `headless_smoke_renders_nodes_without_window`, `empty_state_texts_are_non_empty_single_lines`, `scan_finds_git_repos_sorted`, `scan_ignores_non_repo_dirs_and_files`, `missing_project_is_invalid_and_missing_root_does_not_panic`, `add_and_remove_persist_in_memory`, `toggling_builtin_theme_changes_appearance_and_palette`, `toggling_omarchy_palette_stays_visible_and_toggles_back`, `load_from_explicit_palette_path_reads_omarchy_palette_and_falls_back`, `app_toggle_theme_changes_cached_theme`, `local_app_does_not_require_home_or_daemon_files`, `project_palette_filters_selects_and_closes_on_escape`, `empty_states_and_missing_pi_banner_render_headlessly`, `link_clicked_refuses_non_web_schemes_without_panicking`, `timeline_keeps_messages_and_tool_cards_in_arrival_order` | §12 |
| T9 | Chat session | green | `hive-ui/tests/chat.rs`, `hive-ui/tests/chat_view.rs`, `hive-ui/tests/chat_stream.rs`, `hive-ui/tests/client.rs`, `hive-ui/tests/app_daemon.rs`, `hive-ui/tests/app_resync.rs`, `hive-ui/tests/ui_completeness.rs` | `basic_run_shows_assistant_message`, `basic_run_accumulates_deltas_then_message_end_is_authoritative`, `slow_stream_deltas_in_order_and_cleared_after_end`, `inline_code_in_text_is_preserved_verbatim`, `tool_execution_creates_tool_card_with_summary_and_error_flag`, `queue_update_reflects_steer_and_follow_up_counts`, `compaction_start_and_end_toggle_compacting`, `model_and_thinking_level_reflect_state`, `can_stop_is_true_only_while_running`, `text_end_replaces_accumulated_streaming_text`, `agent_settled_clears_streaming_text_without_message_end`, `aborted_settle_clears_streaming_text_and_stop_request`, `session_state_drives_run_state_and_clears_streaming_when_settled`, `chat_view_renders_basic_run_fixture`, `chat_view_renders_inline_code_fixture`, `chat_view_renders_image_content_placeholder`, `timeline_keeps_messages_and_tool_cards_in_arrival_order`, `client_talks_to_daemon_and_streams_events`, `app_creates_session_prompts_and_receives_daemon_events`, `app_without_daemon_opens_locally_with_status_line`, `app_can_stop_during_daemon_run_and_not_after_settle`, `app_loads_daemon_session_messages_from_sessions_list`, `submit_without_active_session_shows_status_and_keeps_input`, `failing_request_keeps_error_details_and_renders_headlessly`, `resync_resubscribes_from_snapshot_seq_without_duplicate_messages`, `reconnect_reloads_messages_and_subscribes_after_snapshot_seq`, `reconnect_preserves_chat_when_sessions_messages_is_empty`, `replayed_message_also_present_in_fetched_history_is_not_duplicated`, `resync_reloads_history_messages_dropped_from_the_ring`, `duplicate_message_with_same_timestamp_is_suppressed`, `messages_with_different_timestamps_are_both_committed`, `consecutive_identical_messages_without_timestamp_are_suppressed_once`; `pi/` fixtures | §3 UC-2, §5.3, §6, §12 |
| T10 | Multiple sessions per project | green | `hive-ui/tests/sessions.rs`, `hive-ui/tests/session_tabs_view.rs`, `hive-ui/tests/ui_completeness.rs` | `three_sessions_in_same_project_live_at_once`, `switching_active_tab_updates_active_session`, `state_updates_change_badges`, `counts_match_running_waiting_error_and_queued_states`, `closed_tab_is_removed`, `status_badge_view_renders_all_variants`, `session_tabs_view_renders_open_tabs`, `sidebar_shows_grouped_project_sessions_and_activates_tabs`, `close_confirmation_covers_live_pi_states` | §3 UC-3, §7, §12 |
| T11 | History and resume | green | `hive-pi/tests/resume.rs`, `hive-ui/tests/history_view.rs`, `hive-ui/tests/history_page.rs`, `hive-ui/tests/ui_completeness.rs`, `hive-daemon/tests/resume_flow.rs` | `parses_session_file_written_by_testkit`, `skips_unknown_entries_and_blank_lines`, `missing_session_file_is_unavailable`, `malformed_header_is_invalid`, `resume_args_use_session_flag`, `spawn_options_resume_use_session_file`, `filters_by_project_and_state_combine`, `search_narrows_by_title_preset_model_and_id`, `open_returns_summary_with_pi_session_file`, `missing_search_returns_empty_list_and_empty_text`, `history_page_renders_entries_and_empty_state`, `history_view_renders_error_reason_and_details_headlessly`, `app_history_resumes_closed_session_with_restored_messages`, `opening_history_without_daemon_shows_status_line`, `opening_history_entry_with_deleted_session_file_opens_empty_chat_with_marker`, `close_then_resume_preserves_history_and_messages`, `close_kill_then_immediate_resume_survives_stale_old_process_exit`, stale-update unit test `stale_updates_from_replaced_pid_leave_new_session_untouched`, `resume_unknown_session_is_not_found`, `session_file_helper_writes_a_resumable_session`; scenario `session_history` | §3 UC-7, §5.1, §6.1, §14 |
| T12 | Waiting for user and confirmation dialogs | green | `hive-pi/tests/{ui_bridge,state_machine}.rs`, `hive-ui/tests/{prompt_dialog,ui_dialog,ui_fire_and_forget}.rs`, `hive-daemon/tests/{ui_flow,ui_bridge_flow}.rs` | `confirm_ui_request_waits_for_answer_and_finishes_done`, `select_ui_request_accepts_value_answer`, `fifo_queue_shows_head_and_rejects_unknown_answer`, `expire_before_deadline_keeps_requests_and_after_deadline_cancels_due_ones`, `all_dialog_methods_queue_and_map_to_waiting_user`, `state_is_waiting_user_iff_queue_non_empty`, `auto_trust_safe_does_not_auto_answer_untrusted_dialogs`, `extension_ui_request_moves_to_waiting_user_and_back`, `confirm_dialog_renders_and_submits_confirmed_response`, `select_dialog_renders_options_and_submits_value`, `input_and_editor_dialogs_submit_their_text`, `expired_dialog_shows_expired_state_and_cancel_is_cancelled`, `dialog_queue_is_fifo`, `prompt_dialog_view_renders_all_kinds_and_expired_state`, `app_confirm_dialog_submits_answer_and_run_finishes_done`, `app_cancel_dialog_answers_cancelled_and_removes_dialog`, `app_dialog_expires_after_local_timeout_and_dismisses_on_cancel`, `unknown_or_expired_answer_marks_dialog_expired_and_shows_status`, `timed_out_dialog_is_cancelled_and_session_finishes_done`, `malformed_ui_answer_is_rejected_without_cancelling_dialog`, `notify_with_ask_policy_is_published_without_waiting_user`, `notify_with_auto_trust_safe_is_not_published`, `answering_one_of_two_queued_dialogs_stays_waiting_user`, `fire_and_forget_requests_update_ui_without_response`, `set_status_clears_and_editor_text_only_touches_active_session`; scenarios `ask_user`, `ask_user_select`, `ui_two_requests`, `ask_user_timeout`, `ui_notify` | §3 UC-4, §5.4, §7 |
| T13 | Notifications and status file | green | `hive-daemon/tests/{notify,notify_daemon}.rs`, `hive-ui/tests/ui_focus.rs` | `dedup_suppresses_within_window_and_allows_after`, `focus_suppresses_notification_for_active_session`, `orchestrated_done_aggregates_to_one_notification`, `status_file_serializes_with_exact_spec_schema`, `status_fixture_deserializes_and_round_trips`, `write_status_file_is_atomic_and_leaves_no_temp_files`, `status_writer_throttles_and_replaces_content`, `basic_run_writes_status_json_with_done_session`, `ask_user_notifies_when_unfocused_and_focus_suppresses_active_session`, `notify_test_writes_status_file`, `status_json_includes_subscriptions_from_agent_dir`, `crashed_session_appears_in_status_json_with_error_state`, `with_socket_reports_window_focus_and_active_session`, `app_new_writes_focus_to_env_state_dir`, `local_app_never_writes_focus_file`; scenarios `basic_run`, `ask_user`, `crash`, `bar/status.json`, `subs/` fixtures | §11 |
| T14 | Subscription status | green | `hive-core/tests/subs.rs`, `hive-daemon/tests/{subs_status,subs_daemon}.rs`, `hive-ui/tests/{subs_view,subs_page,subs_refresh}.rs` | `parse_model_cache_reads_fixture`, `load_from_agent_dir_reads_active_fallback_and_checked_at`, `parse_auth_check_maps_readiness_states`, `subscache_throttles_checks_to_ttl_and_refresh_bypasses_it`, `quota_log_keeps_errors_for_24_hours`, `subs_status_reports_active_fallback_and_provider_readiness`, `subs_status_missing_agent_dir_returns_nulls_and_unknown`, `subs_status_uses_pi_auth_check_for_provider_readiness`, `quota_error_is_recorded_and_publishes_subs_changed`, `generic_provider_error_is_not_recorded_as_quota_error`, `view_shows_active_fallback_checked_at_and_badges`, `badges_render_all_four_readiness_labels`, `active_badge_is_red_on_quota_error_or_not_ready`, `missing_files_render_unknown_state_without_error`, `subs_page_renders_ready_red_and_unknown_views`, `local_mode_loads_fixtures_from_configured_agent_dir`, `local_mode_missing_agent_dir_is_unknown_without_panic`, `app_shows_daemon_subs_status_and_badges`, `app_subs_status_quota_error_turns_active_badge_red`, `app_subs_status_error_falls_back_to_local_data`, `open_subs_uses_cached_status_without_blocking_event_loop`, `refresh_subs_runs_forced_check_in_background_and_updates_view`, `refresh_subs_error_shows_readable_status_without_panic`; `subs/` fixtures, scenarios `quota_error`, `generic_provider_error` | §3 UC-10, §10 |
| T18 | Pipeline inside pi | green | `hive-pi/tests/pipeline_inside.rs`, `hive-ui/tests/pipeline_view.rs`, `hive-ui/tests/pipeline_page.rs` | pi: `pipeline_fixture_yields_two_done_steps_and_approve_verdict`, `request_changes_fixture_yields_request_changes_verdict`, `failed_subagent_tool_call_marks_step_failed`, `extract_verdict_handles_case_and_trailing_text`, `extract_verdict_last_line_wins`, `extract_verdict_returns_none_without_verdict_line`, `preset_args_for_known_presets`; UI: `pipeline_fixture_renders_two_step_stepper`, `approve_verdict_is_success`, `request_changes_verdict_is_warning`, `no_verdict_before_review`, `pipeline_view_renders_fixture_headlessly`, `pipeline_view_renders_empty_run`, `pipeline_page_strings_are_english`; `pi/pipeline_inside.jsonl`, `pi/pipeline_request_changes.jsonl` | §3 UC-6 (A), §5 |
| T19 | Orchestration in the app | green | `hive-core/tests/orchestrator.rs`, `hive-daemon/tests/orchestrator.rs` | core: `parse_numbered_plan_with_three_tasks_and_bodies`, `parse_plan_rejects_text_without_numbered_tasks`, `parse_plan_fallback_parses_bullets_and_headings`, `default_config_matches_spec`, `happy_path_three_tasks_reaches_done`, `failed_coder_is_recorded_without_aborting`, `two_request_changes_rounds_reuse_coder_sessions`, `third_request_changes_fails_with_max_fix_rounds_exceeded`; daemon (`run_orchestration` fake-pi): `happy_path_three_coders_then_approve`, `failed_coder_does_not_abort_run`, `request_changes_fix_round_reuses_coder_sessions_then_approves`; scenarios `basic_run`, `crash`, `review_approve`, `review_request_changes`, fixture `pi/plan_three_tasks.jsonl` | §3 UC-6 (B), §8.3 |
| T20 | Parallel agents and subscriptions | green | `hive-core/tests/scheduling.rs`, `hive-daemon/tests/concurrency.rs` | core: `six_submissions_with_limit_three_start_three_and_queue_three`, `on_finished_starts_next_queued_request_in_fifo_order`, `override_is_respected_and_unavailable_override_is_queued`, `planner_and_reviewer_prefer_active`, `coders_distribute_active_and_fallback_per_documented_rule`, `fallback_unavailable_keeps_active`, `no_subscription_available_queues_request`, `on_finished_with_empty_queue_returns_none`, `is_active_tracks_slot_holders_only`; daemon: `concurrency_limit_queues_extra_sessions_and_starts_them_after_slot_frees`, `aborting_running_session_releases_slot_and_starts_queued`, `prompt_on_inactive_session_is_rejected_when_limit_is_full`, `resume_is_rejected_when_limit_is_full_and_succeeds_after_slot_frees`, `closing_queued_session_marks_stopped_and_never_spawns`; scenario `slow_stream` | §3 UC-3, §10, §13 |
| T21 | Shell tab | green | `hive-term/tests/terminal.rs`, `hive-ui/tests/terminal_view.rs`, `hive-ui/tests/terminal_page.rs` | hive-term (real PTY on `libc::forkpty`): `echo_pwd_prints_project_path`, `output_markers_arrive_in_order`, `resize_before_and_after_output_succeeds`, `close_kills_shell_and_its_children`, `drop_kills_shell_process`, `two_panes_are_independent`; view model: `open_close_and_activate_update_state`, `closing_one_tab_keeps_the_other`, `tabs_remember_project_path_and_title`, `closing_last_tab_leaves_empty_state_text`; page: `terminal_page_strings_are_english`, `terminal_page_empty_state_renders_headlessly`, `terminal_page_live_pane_renders_and_receives_input`, `app_terminal_tab_open_submit_and_close` | §3 UC-9, §12 |
| T22 | Omarchy bar widget | green | `hive-cli/tests/bar_widget.rs`, `hive-daemon/tests/notify_daemon.rs` | `bar_status_fixture_has_fields_the_widget_needs`, `bar_widget_plugin_dir_and_manifest_exist`, `bar_widget_qml_reads_status_and_focuses_session`, `bar_widget_hides_when_daemon_is_absent`, `bar_widget_passes_omarchy_look_plugin_check` (skips when `omarchy` is absent), `bar_widget_handles_hostile_status_without_qml_errors` (text sanitisation, session-id allowlist, no AutoText), heartbeat: `status_json_heartbeat_advances_updated_at_without_state_change`; `bar/status.json` | §3 UC-8, §11 |
| T23 | Packaging | green | `hive-cli/tests/packaging.rs` | `systemd_unit_is_valid_and_has_no_secrets`, `desktop_entry_is_valid`, `icon_is_svg`, `pkgbuild_builds_and_packages_all_binaries`, `pkgbuild_passes_makepkg_printsrcinfo_when_available` (skips when `makepkg` is absent) | §4, §13, §17 |
| T24 | Release | green | `hive-cli/tests/release.rs`, `hive-store/tests/upgrade.rs` | `readme_documents_install_and_limitations`, `architecture_doc_is_present`, `adr_directory_has_at_least_one_record`, `changelog_mentions_release_version_and_date`, `ci_workflow_runs_fmt_clippy_tests_and_build`, `license_is_mit`; shared with T4: `upgrade_from_schema_v1_preserves_data_and_adds_module_tables` | §15, §17 |
| T72 | Module contract and registry | green | `hive-mod-api/tests/contract.rs`, `hive-mod-demo/tests/demo.rs`, `hive-store/tests/modules.rs`, `hive-daemon/tests/{modules_host,modules_cache,modules_e2e}.rs` | contract/registry/idempotency: `module_id_validation`, `semver_validation`, `empty_registry_works`, `registry_register_get_and_enabled_order`, `configure_works_through_arc_dyn_module`, `action_spec_validation_enforces_write_confirmation_and_field_ids`, `registry_rejects_invalid_and_duplicates`, `idempotency_key_is_stable_and_distinct`, `idempotency_policy_mapping`; store: `migrations_v2_run_and_are_idempotent`, `modules_upsert_list_toggle_and_error`, `module_items_replace_and_fetched_at`, `module_actions_idempotency_updates_existing_row`, `module_actions_without_key_create_distinct_rows`, `module_actions_have_unique_idempotency_index`, `invalid_module_action_status_is_rejected`, `existing_tables_still_work_after_v2_migration`; host: `panicking_module_fetch_is_isolated_and_empty_registry_is_empty`, `hanging_module_fetch_times_out_within_deadline`, `unavailable_health_surfaces_in_module_list`, `panicking_describe_does_not_take_down_host`; cache: `refresh_stores_demo_items_and_items_reads_them_back`, `fresh_cache_skips_fetch_and_expired_cache_refetches`, `failing_module_returns_stale_cached_snapshot_and_reports_error`, `unknown_module_is_an_error`, `filtered_refresh_keeps_full_snapshot_and_filters_on_read`, `failed_refresh_stale_fallback_keeps_filter_applied`; IPC: `modules_list_items_item_and_configure_over_ipc`; `demo.rs` suite | §9.1, §9.2, §13, §14 |
| T73 | Demo module and universal source tab | green | `hive-mod-demo/tests/demo.rs`, `hive-daemon/tests/modules_e2e.rs`, `hive-ui/tests/{modules_view,modules_page}.rs` | `demo.rs` suite (`fetch_returns_all_fixture_items`, `fetch_query_filter_narrows_items`, `describe_known_item_has_three_actions`, `describe_unknown_item_is_not_found`, `all_write_actions_require_confirmation`, `dry_run_does_not_mutate_state`, `real_perform_updates_state_in_fetch_and_describe`, `demo_error_perform_fails`, `comment_requires_text`, `unknown_action_and_item_fail`, `configure_validates_items_per_refresh`, `health_is_ready`, `fixture_is_valid_json_with_twenty_entries`), `kernel_does_not_branch_on_demo_module_id`, `demo_module_items_contract`; UI: `demo_items_render_in_groups_and_preserve_order`, `filters_by_state_query_and_label`, `demo_error_item_and_truncated_marker`, `run_agent_prompt_contains_item_context`, `module_error_is_isolated_per_tab`, `empty_and_disabled_tabs_show_explanatory_text`, `item_row_exposes_module_action_specs`, `module_page_strings_are_english`, `module_view_renders_states_groups_actions_and_filters_headlessly`, `app_modules_tab_and_run_agent_flow`, `app_module_items_error_and_disabled_module_are_isolated`; `modules/demo_items.json` | §3 UC-5, §9.1, §9.3, §12 |
| T74 | Confirmed actions (shared policy) | green | `hive-daemon/tests/{modules_action_queue,modules_e2e}.rs`, `hive-ui/tests/{action_dialog,action_dialog_page}.rs` | queue: `rate_limit_pauses_after_sixty_actions_until_next_minute`, `rejected_action_is_skipped_and_never_calls_perform`, `dry_run_never_records_done_and_does_not_mutate_module_state`, `failed_perform_records_failed_with_reason`, `duplicate_idempotency_key_does_not_call_perform_twice`, `actions_execute_in_submit_order`, `duplicate_pending_key_is_enqueued_once_before_drain`, `derived_day_key_dedupes_same_day_and_rolls_over_next_day`; e2e: `modules_act_dry_run_errors_and_degradation`, `modules_act_rejects_payload_item_id_mismatch`, `successful_write_invalidates_module_items_cache`; view model: `comment_action_requires_text_and_validates`, `in_progress_action_has_no_fields`, `select_field_maps_selected_index_to_option_value`, `duration_field_validates_and_previews_minutes`, `dry_run_preview_shows_payload_and_never_becomes_done`, `confirm_from_editing_is_rejected`, `cancel_yields_cancelled_and_never_done`, `failed_result_yields_failed_with_reason`, `successful_result_yields_done_with_message`, `unknown_field_id_set_and_select_error`; page: `action_dialog_view_renders_fields_preview_and_states`, `app_action_dialog_dry_run_confirm_done_and_cancel_flow` | §3 UC-5, §9.2, §9.3 |

T25–T35 are v1.1 (`docs/plan-v1.1.md`) and are out of scope of this suite.

## Known gaps and deliberately deferred

- **Headless Iced rendering**: `hive-ui` now depends on Iced 0.14 (`advanced`,
  `markdown`, `thread-pool`, `tiny-skia`, `wayland`). The headless tests in
  `gui_smoke.rs`, `chat_view.rs`, `session_tabs_view.rs`, `history_page.rs` and
  `ui_completeness.rs` build the real view `Element`s and materialize the widget
  tree with `iced::advanced::widget::Tree::new`, without a window, compositor or
  GPU, then count nodes. The standalone app tests use `App::local(config)`, which
  builds a cached theme and never reads `$HOME`, Omarchy theme files or a daemon
  socket; the theme toggle only rebuilds the cached palette (no per-frame file
  reads). Limits: the tests do not call `layout`/`draw` and do not instantiate a
  renderer backend, so they verify the genuine widget tree and that views accept
  the models/fixtures, not pixel output, layout geometry, keyboard focus or real
  pointer input (shortcut and key events are fed as `Message::Keyboard` values
  directly); the live window event loop of the `hive` binary is covered only by
  manual runs.
- **Reconnect/resync history and dedup**: connecting or reconnecting reads
  `state.snapshot` (the daemon now reads `latest_seq()` before querying the store, so the
  stream is at-least-once and replayed state events are idempotent), clears the loaded
  markers and reloads `sessions.messages` for snapshot sessions. An empty
  `sessions.messages` response (the daemon returns one for sessions without a live pi
  process, e.g. Done/closed/resumed tabs) never replaces displayed chat, so bubbles
  survive reconnect. A seq-gap resync reloads snapshot session histories before
  resubscribing from the new snapshot seq, recovering messages dropped from the replay
  ring; overlap between fetched history and replayed events (`seq > snapshot seq`) is
  deduped in `ChatModel` by `(role, text, timestamp)` when pi provides a timestamp, and
  only by consecutive identical `(role, text)` when it does not. Remaining limitation:
  messages without a timestamp can still duplicate if replayed non-consecutively, and a
  restarted app cannot recover history for a non-live session from `sessions.messages`
  alone (it returns empty; use the History page resume flow).
- **Blocking daemon requests on the UI thread**: most of the GUI update loop uses the
  synchronous `hive-ui::client::DaemonClient` directly (connect, `projects.*`,
  `sessions.*`, `state.snapshot`, etc., each with a 10 s socket timeout), so a slow
  or wedged daemon blocks the Iced update/tick while such a request is in flight.
  Event draining is non-blocking via a background reader thread on a 50 ms tick,
  failed reconnects are throttled to one attempt per second, and subscriptions
  loading/Refresh runs on a short-lived background thread whose result is drained on
  the tick (so the UI never waits for `subs.status`). Other requests are not yet
  offloaded to a worker. This is a known M2 limitation to revisit together with the
  v1.1 stability work.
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
- **`on_ui_request` terminal-state guard is untested**: the daemon logs a warning and
  skips the `WaitingUser` transition (still publishing the request and scheduling any
  expiry) when a blocking UI request arrives for a session already in a terminal state.
  There is no dedicated test asserting this path.
- **Quota error classification and log residuals**: `hive_pi::state::is_quota_error`
  is deliberately broad substring matching (`quota`, `balance`, `insufficient`,
  `limit`, `credit`, `429`, `402`), so unrelated messages containing those words can
  be classified as quota errors, and there is no unit test for the classifier inside
  `hive-pi` (only the daemon-level tests). A quota error is recorded only on the
  transition to `Error` (which dedupes `MessageEnd` + `TurnEnd`); `QuotaLog` keeps a
  `Vec` that is filtered to the 24 h window on read but never pruned on write; and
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
- **Link opening**: clicking an `http`/`https` link in chat spawns `xdg-open` with
  stdio detached (fire-and-forget, no status feedback). All other schemes
  (`javascript:`, `file:`, `mailto:`, text with newlines or empty strings) are
  refused without spawning anything.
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
- **Orchestration is not exposed over IPC in v1 (M5)**: `run_orchestration`
  (`crates/hive-daemon/src/orchestrator_task.rs`) is the integration seam exercised by the daemon
  tests with fake-pi scenarios; there is no `orchestration.start` IPC method or GUI trigger yet,
  so the orchestration state machine is covered only through its crate-level API and that
  fake-pi seam, not through a live `hived` session. The pipeline-inside-pi stepper is wired into
  live sessions (`session.tool` now carries `args` on start and `result`/`duration_ms` on end),
  while its UI is verified by fixture-driven view-model and headless render tests.
- **Terminal backend is a minimal plain-text PTY (M6/T21)**: `hive-term` uses
  `libc::forkpty` instead of `iced_term` (see `docs/adr/0010-terminal-backend-forkpty.md`).
  The screen is a bounded (64 KiB) plain-text buffer with ANSI/VT escape sequences
  stripped, `\r` dropped and backspaces applied; it is not a full terminal emulator
  (no cursor addressing, scrollback or alternate-screen handling), so full-screen TUI
  programs may render imperfectly. Tests cover shell output, input ordering, resize,
  process-group cleanup and tab state, not pixel rendering.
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
  criterion closed) with read-only database inspection and redacted config errors, covered
  by `crates/hive-cli/tests/doctor.rs`. `scripts/install-check.sh` automates the packaging
  and staged-runtime check, `scripts/demo-scenario.sh` automates the spec §17.1 phases
  headlessly with fake-pi (pipeline/shell phases delegate to the focused cargo tests), and
  `scripts/soak.sh --fast` automates the 5-minute T27/§17.2 acceptance soak. Remaining
  manual checks: the default 2-hour, 8-session soak from spec §13/§15 (not part of
  `cargo test`; `scripts/soak.sh` with no options is the assisted run — it fails on
  `error`/`interrupted` sessions, daemon death/unresponsiveness or peak RSS above 300 MB;
  `--seconds N`, `--sessions N`, `--scenario NAME` and `HIVE_SOAK_NO_BUILD`/`HIVE_BIN_DIR`
  shorten or reuse binaries), real-GUI window/desktop interactions (the headless Iced and
  fake-pi tests do not open a window or desktop notification daemon), and the real-pi smoke
  checklist (spec §15). `crates/hive-cli/tests/{soak,install_check,demo_scenario}.rs` pin
  the script contracts and run fast smokes (3 s soak, `--skip-cargo-tests` demo) when the
  helper binaries are built next to `hive-cli`.
- **Real pi smoke tests**: creating a session, prompting, answering a UI request,
  stopping and resuming against the real `pi` are a manual checklist before release
  (spec §15); all automated integration tests use fake-pi.
- **Tracker modules Nexus/Trello**: only fixture payloads (`fixtures/nexus/`,
  `fixtures/trello/`) exist in v1; the real modules are v1.1 (T75–T77).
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
4. If the test needs a new fake-pi scenario or JSON fixture, add it under
   `crates/hive-testkit/fixtures/` (scenario files under `scenarios/`, event streams
   under `pi/`) and expose/use it via `hive-testkit` helpers.
5. Update the task → tests table in this file. If the task id is new, add it to the
   `tasks` list at the top of `scripts/test-spec.sh` so the per-task summary groups
   its tests correctly.
6. Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace` and `scripts/test-spec.sh`.
