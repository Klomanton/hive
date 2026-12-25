//! Unix socket server, request dispatch and the session actor of `hived`, see spec §4, §6.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hive_core::domain::now_unix;
use hive_core::scheduling::{Decision, Role, SessionRequest, SubscriptionChoice};
use hive_core::subs::load_from_agent_dir;
use hive_core::{Project, SessionId, SessionState, SessionSummary};
use hive_ipc::event_names;
use hive_ipc::{
    decode_line, encode_line, is_known_method, HelloResult, IpcError, Request, Response,
    METHOD_DAEMON_SHUTDOWN, METHOD_EVENTS_SUBSCRIBE, METHOD_HELLO, METHOD_MODULES_ACT,
    METHOD_MODULES_CONFIGURE, METHOD_MODULES_ITEM, METHOD_MODULES_ITEMS, METHOD_MODULES_LIST,
    METHOD_NOTIFY_TEST, METHOD_PROJECTS_ADD, METHOD_PROJECTS_LIST, METHOD_PROJECTS_REMOVE,
    METHOD_SESSIONS_ABORT, METHOD_SESSIONS_CLOSE, METHOD_SESSIONS_CREATE,
    METHOD_SESSIONS_FOLLOW_UP, METHOD_SESSIONS_LIST, METHOD_SESSIONS_MESSAGES,
    METHOD_SESSIONS_PROMPT, METHOD_SESSIONS_RENAME, METHOD_SESSIONS_RESUME,
    METHOD_SESSIONS_SET_MODEL, METHOD_SESSIONS_SET_THINKING, METHOD_SESSIONS_STEER,
    METHOD_SESSIONS_UI_RESPONSE, METHOD_STATE_SNAPSHOT, METHOD_SUBS_STATUS, PROTOCOL_VERSION,
};
use hive_mod_api::{Filter, Health, ItemDetail, ModuleError};
use hive_pi::state::is_quota_error;
use hive_pi::ui::ExtensionUiResponse;
use hive_pi::ui_bridge::{safe_log_line, SubmitOutcome};
use hive_pi::{provider_error_reason, state_transition, Command, Event as PiEvent, SpawnOptions};
use hive_store::SessionFilter;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::modules::{QueueOutcome, QueuedAction, DEFAULT_TIMEOUT};
use crate::notify::StatusCounts;
use crate::subs::PiAuthCheck;
use crate::supervisor::{self, Session, Update};
use crate::{
    lock, Daemon, DaemonError, DaemonOptions, EndedSession, PendingStart, ENDED_SESSIONS_CAP,
    ENDED_SESSION_TTL_SECS,
};

/// Response timeout of synchronous pi commands (`get_state`, `set_model`, ...).
const PI_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Grace period between SIGTERM and SIGKILL for pi process groups on shutdown.
const KILL_GRACE: Duration = Duration::from_secs(3);
/// Rewrites `status.json` at least this often even when nothing changes, so the bar widget's
/// 10 s staleness check keeps a live daemon visible (spec §11).
const STATUS_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

/// Serves the daemon until `daemon.shutdown` or SIGTERM/SIGINT.
pub async fn serve(options: DaemonOptions) -> Result<(), DaemonError> {
    let (daemon, updates_rx) = Daemon::new(options)?;

    if daemon.paths.socket_file.exists() {
        match UnixStream::connect(&daemon.paths.socket_file).await {
            Ok(_) => {
                return Err(DaemonError::AlreadyRunning(
                    daemon.paths.socket_file.display().to_string(),
                ))
            }
            Err(_) => {
                let _ = std::fs::remove_file(&daemon.paths.socket_file);
            }
        }
    }
    let listener = UnixListener::bind(&daemon.paths.socket_file)?;
    std::fs::set_permissions(
        &daemon.paths.socket_file,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )?;
    let _ = std::fs::write(&daemon.paths.pid_file, format!("{}\n", std::process::id()));
    mark_stale_sessions(&daemon);
    daemon.log(
        "info",
        &format!(
            "hived {} started, socket {}",
            hive_ipc::DAEMON_VERSION,
            daemon.paths.socket_file.display()
        ),
    );

    let consumer = tokio::spawn(consume_updates(Arc::clone(&daemon), updates_rx));
    let status_task = tokio::spawn(status_loop(Arc::clone(&daemon)));
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

    loop {
        tokio::select! {
            _ = daemon.shutdown.notified() => break,
            _ = sigterm.recv() => break,
            _ = tokio::signal::ctrl_c() => break,
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let daemon = Arc::clone(&daemon);
                        tokio::spawn(async move { handle_connection(daemon, stream).await });
                    }
                    Err(err) => daemon.log("warn", &format!("accept failed: {err}")),
                }
            }
        }
    }

    drop(listener);
    shutdown_sessions(&daemon).await;
    consumer.abort();
    status_task.abort();
    daemon.shutdown_worker();
    let _ = std::fs::remove_file(&daemon.paths.socket_file);
    let _ = std::fs::remove_file(&daemon.paths.pid_file);
    daemon.log("info", "hived stopped");
    Ok(())
}

fn mark_stale_sessions(daemon: &Daemon) {
    let store = lock(&daemon.store);
    let Ok(sessions) = store.sessions(&SessionFilter::default()) else {
        return;
    };
    for summary in sessions {
        if !summary.state.is_terminal() && summary.state != SessionState::Stopped {
            let _ = store.update_session_state(&summary.id, SessionState::Interrupted, now_unix());
        }
    }
}

/// Terminates all pi process groups: SIGTERM, then SIGKILL after the grace period.
async fn shutdown_sessions(daemon: &Arc<Daemon>) {
    let sessions: Vec<Arc<Session>> = lock(&daemon.sessions).values().cloned().collect();
    if sessions.is_empty() {
        return;
    }
    for session in &sessions {
        session.signal_group(libc::SIGTERM);
    }
    let deadline = tokio::time::Instant::now() + KILL_GRACE;
    while !lock(&daemon.sessions).is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for session in &sessions {
        if !session.state().is_terminal() {
            session.signal_group(libc::SIGKILL);
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
}

// -- supervisor updates ---------------------------------------------------------------------

async fn status_loop(daemon: Arc<Daemon>) {
    let mut interval = tokio::time::interval(Duration::from_millis(250));
    let mut last_heartbeat = tokio::time::Instant::now();
    loop {
        interval.tick().await;
        drain_due_actions(&daemon);
        if last_heartbeat.elapsed() >= STATUS_HEARTBEAT_INTERVAL {
            last_heartbeat = tokio::time::Instant::now();
            daemon.schedule_status_flush();
        } else if daemon.status_dirty.load(Ordering::Acquire) {
            daemon.request_status_flush();
        }
    }
}

struct DrainGuard(Arc<Daemon>);

impl Drop for DrainGuard {
    fn drop(&mut self) {
        self.0.action_drain_active.store(false, Ordering::Release);
    }
}

fn drain_due_actions(daemon: &Arc<Daemon>) {
    let now_ms = now_unix_ms();
    let due = {
        let queue = lock(&daemon.action_queue);
        queue.pending_len() > 0 && queue.next_eligible_ms().is_none_or(|at| at <= now_ms)
    };
    if !due || daemon.action_drain_active.swap(true, Ordering::AcqRel) {
        return;
    }
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || {
        let guard = DrainGuard(daemon);
        let now_ms = now_unix_ms();
        let _ = lock(&guard.0.action_queue).drain(now_ms);
    });
}

/// Result of feeding one supervisor update to the session actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateOutcome {
    Applied,
    Stale,
}

async fn consume_updates(daemon: Arc<Daemon>, mut rx: mpsc::UnboundedReceiver<Update>) {
    let mut logged_stale: HashSet<(SessionId, u32)> = HashSet::new();
    while let Some(update) = rx.recv().await {
        let (session_id, pid) = match &update {
            Update::PiEvent {
                session_id, pid, ..
            }
            | Update::UiRequest {
                session_id, pid, ..
            }
            | Update::Exited {
                session_id, pid, ..
            } => (session_id.clone(), *pid),
        };
        let outcome = match update {
            Update::PiEvent {
                session_id,
                pid,
                event,
            } => on_pi_event(&daemon, &session_id, pid, event),
            Update::UiRequest {
                session_id,
                pid,
                request,
            } => on_ui_request(&daemon, &session_id, pid, request),
            Update::Exited {
                session_id,
                pid,
                code,
                stderr_tail,
            } => on_exit(&daemon, &session_id, pid, code, stderr_tail),
        };
        if outcome == UpdateOutcome::Stale && logged_stale.insert((session_id.clone(), pid)) {
            daemon.log(
                "info",
                &format!(
                    "ignored stale update from exited pi pid={pid} session={}",
                    session_id.as_str()
                ),
            );
        }
    }
}

/// Returns the currently live session for `session_id` only when it is still owned by `pid`.
fn live_session_matching_pid(
    daemon: &Arc<Daemon>,
    session_id: &SessionId,
    pid: u32,
) -> Option<Arc<Session>> {
    lock(&daemon.sessions)
        .get(session_id)
        .filter(|session| session.pid() == pid)
        .cloned()
}

fn on_pi_event(
    daemon: &Arc<Daemon>,
    session_id: &SessionId,
    pid: u32,
    event: PiEvent,
) -> UpdateOutcome {
    let Some(session) = live_session_matching_pid(daemon, session_id, pid) else {
        return UpdateOutcome::Stale;
    };
    let ts = now_unix();
    let payload = serde_json::to_value(&event).unwrap_or(Value::Null);
    let session_model = {
        let store = lock(&daemon.store);
        let _ = store.append_event(Some(session_id), event.kind(), &payload, ts);
        store
            .session(session_id)
            .ok()
            .flatten()
            .and_then(|summary| summary.model)
    };

    match &event {
        PiEvent::MessageEnd { message } => {
            daemon.publish(
                event_names::SESSION_MESSAGE,
                json!({"session_id": session_id.as_str(), "message": message}),
            );
        }
        PiEvent::MessageUpdate { .. } => {
            if let Some(delta) = event.text_delta() {
                daemon.publish(
                    event_names::SESSION_DELTA,
                    json!({"session_id": session_id.as_str(), "delta": delta}),
                );
            }
        }
        PiEvent::ToolExecutionStart {
            tool_call_id,
            tool_name,
            args,
        } => {
            daemon.publish(
                event_names::SESSION_TOOL,
                json!({
                    "session_id": session_id.as_str(),
                    "tool_call_id": tool_call_id,
                    "tool_name": tool_name,
                    "phase": "start",
                    "args": args,
                }),
            );
        }
        PiEvent::ToolExecutionEnd {
            tool_call_id,
            tool_name,
            result,
            is_error,
            duration_ms,
        } => {
            daemon.publish(
                event_names::SESSION_TOOL,
                json!({
                    "session_id": session_id.as_str(),
                    "tool_call_id": tool_call_id,
                    "tool_name": tool_name,
                    "phase": "end",
                    "is_error": is_error,
                    "result": result,
                    "duration_ms": duration_ms,
                }),
            );
        }
        PiEvent::QueueUpdate {
            steering,
            follow_up,
        } => {
            daemon.publish(
                event_names::SESSION_QUEUE,
                json!({
                    "session_id": session_id.as_str(),
                    "steering": steering.len(),
                    "follow_up": follow_up.len(),
                }),
            );
        }
        _ => {}
    }

    let current = session.state();
    let next = state_transition(current, &event);
    let reason = provider_error_reason(&event);
    if next != current {
        session.set_state(next);
        if let Some(reason) = &reason {
            session.set_last_error(Some(reason.clone()));
        }
        // Only quota/balance-classified provider errors go into the quota log and announce
        // `subs.changed`; network/5xx/invalid-model errors still end the session as `error`.
        // Recording only on the transition to `error` also dedupes MessageEnd + TurnEnd.
        if next == SessionState::Error {
            if let Some(reason) = reason.as_deref().filter(|reason| is_quota_error(reason)) {
                let (provider, _) = split_model(session_model.as_deref());
                if let Some(provider) = provider {
                    lock(&daemon.quota_log).record(&provider, reason, ts);
                    daemon.publish(
                        event_names::SUBS_CHANGED,
                        json!({
                            "reason": "quota_error",
                            "provider": provider,
                            "ts": ts,
                        }),
                    );
                }
            }
        }
        persist_state(daemon, session_id, next, reason.as_deref());
        publish_state(daemon, session_id, next);
    }
    UpdateOutcome::Applied
}

fn on_ui_request(
    daemon: &Arc<Daemon>,
    session_id: &SessionId,
    pid: u32,
    request: hive_pi::ExtensionUiRequest,
) -> UpdateOutcome {
    let Some(session) = live_session_matching_pid(daemon, session_id, pid) else {
        return UpdateOutcome::Stale;
    };
    daemon.log("info", &safe_log_line(&request));
    let now_ms = now_unix_ms();
    let policy = daemon.config.general.ui_policy;
    let (outcome, deadline_ms) = session.submit_ui_request(request.clone(), now_ms, policy);
    match outcome {
        SubmitOutcome::Dialog => {
            let current = session.state();
            if current.is_terminal() {
                daemon.log(
                    "warn",
                    &format!(
                        "ignoring UI dialog state change for terminal session={} state={}",
                        session_id.as_str(),
                        current.as_str()
                    ),
                );
            } else if session.ui_state(current) == SessionState::WaitingUser
                && session.set_state_if(current, SessionState::WaitingUser)
            {
                persist_state(daemon, session_id, SessionState::WaitingUser, None);
                publish_state(daemon, session_id, SessionState::WaitingUser);
            }
            daemon.publish(
                event_names::SESSION_UI_REQUEST,
                json!({
                    "session_id": session_id.as_str(),
                    "request": request,
                }),
            );
            if let Some(deadline_ms) = deadline_ms {
                schedule_ui_expiry(
                    Arc::clone(daemon),
                    Arc::clone(&session),
                    session_id.clone(),
                    deadline_ms,
                );
            }
        }
        SubmitOutcome::FireAndForget => {
            daemon.publish(
                event_names::SESSION_UI_REQUEST,
                json!({
                    "session_id": session_id.as_str(),
                    "request": request,
                }),
            );
        }
        SubmitOutcome::AutoAcknowledged => {}
    }
    UpdateOutcome::Applied
}

fn schedule_ui_expiry(
    daemon: Arc<Daemon>,
    session: Arc<Session>,
    session_id: SessionId,
    deadline_ms: u64,
) {
    tokio::spawn(async move {
        let wait_ms = deadline_ms.saturating_sub(now_unix_ms());
        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
        let expired = session.expire_ui_requests(now_unix_ms());
        let still_live = lock(&daemon.sessions)
            .get(&session_id)
            .is_some_and(|live| Arc::ptr_eq(live, &session));
        if !still_live {
            return;
        }
        // Publish the transition before talking to pi so a fast `agent_settled` cannot race
        // ahead of `waiting_user -> running`.
        if session.set_running_if_ui_idle() {
            persist_state(&daemon, &session_id, SessionState::Running, None);
            publish_state(&daemon, &session_id, SessionState::Running);
        }
        let still_live = lock(&daemon.sessions)
            .get(&session_id)
            .is_some_and(|live| Arc::ptr_eq(live, &session));
        if !still_live {
            return;
        }
        for response in &expired {
            if let Err(err) = session.respond_ui(response) {
                daemon.log(
                    "warn",
                    &format!(
                        "cannot send expired UI response session={}: {err}",
                        session_id.as_str()
                    ),
                );
            }
        }
    });
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn on_exit(
    daemon: &Arc<Daemon>,
    session_id: &SessionId,
    pid: u32,
    code: Option<i32>,
    stderr_tail: Vec<String>,
) -> UpdateOutcome {
    let removed = {
        let mut sessions = lock(&daemon.sessions);
        let matches = sessions
            .get(session_id)
            .is_some_and(|session| session.pid() == pid);
        if matches {
            sessions.remove(session_id)
        } else {
            None
        }
    };
    let Some(session) = removed else {
        // Already closed by the user or replaced by a new process under the same session id.
        return UpdateOutcome::Stale;
    };
    let current = session.state();
    if current.is_terminal() {
        let since = lock(&daemon.session_since)
            .get(session_id)
            .copied()
            .unwrap_or_else(now_unix);
        remember_ended_session(daemon, session_id, current, since);
        prune_session_tracking(daemon, session_id);
        daemon.schedule_status_flush();
        return UpdateOutcome::Applied;
    }
    let next = if code == Some(0) {
        SessionState::Stopped
    } else {
        SessionState::Error
    };
    let reason = if next == SessionState::Error {
        let tail = stderr_tail.join(" | ");
        let text = if tail.is_empty() {
            format!(
                "pi exited with code {}",
                code.map_or("signal".to_owned(), |c| c.to_string())
            )
        } else {
            format!(
                "pi exited with code {}: {tail}",
                code.map_or("signal".to_owned(), |c| c.to_string())
            )
        };
        Some(text)
    } else {
        None
    };
    let ts = now_unix();
    session.set_state(next);
    if let Some(reason) = &reason {
        session.set_last_error(Some(reason.clone()));
    }
    persist_state(daemon, session_id, next, reason.as_deref());
    remember_ended_session(daemon, session_id, next, ts);
    publish_state(daemon, session_id, next);
    prune_session_tracking(daemon, session_id);
    UpdateOutcome::Applied
}

fn remember_ended_session(
    daemon: &Daemon,
    session_id: &SessionId,
    state: SessionState,
    since: i64,
) {
    let now = now_unix();
    let mut ended = lock(&daemon.ended_sessions);
    ended.insert(
        session_id.clone(),
        EndedSession {
            state,
            since,
            ended_at: now,
        },
    );
    ended.retain(|_, entry| now.saturating_sub(entry.ended_at) <= ENDED_SESSION_TTL_SECS);
    if ended.len() > ENDED_SESSIONS_CAP {
        let mut by_age: Vec<(SessionId, i64)> = ended
            .iter()
            .map(|(id, entry)| (id.clone(), entry.ended_at))
            .collect();
        by_age.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.as_str().cmp(b.0.as_str())));
        let excess = ended.len() - ENDED_SESSIONS_CAP;
        for (id, _) in by_age.into_iter().take(excess) {
            ended.remove(&id);
        }
    }
}

fn prune_session_tracking(daemon: &Daemon, session_id: &SessionId) {
    lock(&daemon.launched_from_ui).remove(session_id);
    lock(&daemon.session_since).remove(session_id);
}

fn persist_state(
    daemon: &Daemon,
    session_id: &SessionId,
    state: SessionState,
    last_error: Option<&str>,
) {
    let store = lock(&daemon.store);
    let ts = now_unix();
    let _ = store.update_session_state(session_id, state, ts);
    if let Ok(Some(mut summary)) = store.session(session_id) {
        let mut changed = false;
        if let Some(error) = last_error {
            if summary.last_error.as_deref() != Some(error) {
                summary.last_error = Some(error.to_owned());
                changed = true;
            }
        }
        if state.is_terminal() && summary.ended_at.is_none() {
            summary.ended_at = Some(ts);
            changed = true;
        }
        if changed {
            summary.updated_at = ts;
            let _ = store.update_session(&summary);
        }
    }
}

fn publish_state(daemon: &Arc<Daemon>, session_id: &SessionId, state: SessionState) {
    daemon.publish(
        event_names::SESSION_STATE,
        json!({"session_id": session_id.as_str(), "state": state.as_str()}),
    );
    daemon.record_state_transition(session_id, state);
    // Every terminal transition releases its concurrency slot here, regardless of which path
    // (pi event, abort, close, prompt/resume error) produced it. `Scheduler::on_finished`
    // ignores ids that no longer hold a slot, so repeated terminal publishes are harmless.
    if state.is_terminal() {
        release_slot_and_maybe_start_next(daemon, session_id);
    }
}

// -- connection loop ------------------------------------------------------------------------

struct Subscription {
    replay: Vec<hive_ipc::Event>,
    receiver: mpsc::UnboundedReceiver<hive_ipc::Event>,
}

async fn handle_connection(daemon: Arc<Daemon>, stream: UnixStream) {
    let (read_half, write_half) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut writer = write_half;
        while let Some(line) = out_rx.recv().await {
            if writer.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    let mut hello_done = false;
    let mut forwarders: Vec<JoinHandle<()>> = Vec::new();

    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match decode_line(&line) {
            Ok(request) => request,
            Err(err) => {
                let id = serde_json::from_str::<Value>(&line)
                    .ok()
                    .and_then(|value| value.get("id").and_then(Value::as_str).map(str::to_owned))
                    .unwrap_or_default();
                send_line(&out_tx, &Response::error(id, err));
                continue;
            }
        };

        if !hello_done && request.method != METHOD_HELLO {
            send_line(
                &out_tx,
                &Response::error(
                    request.id,
                    IpcError::invalid_request("hello must be the first request"),
                ),
            );
            continue;
        }

        let (response, subscription) = dispatch(&daemon, &request, &mut hello_done).await;
        let ok = response.is_ok();
        send_line(&out_tx, &response);

        if let Some(subscription) = subscription {
            let out = out_tx.clone();
            forwarders.push(tokio::spawn(async move {
                for event in subscription.replay {
                    if let Ok(line) = encode_line(&event) {
                        if out.send(line).is_err() {
                            return;
                        }
                    }
                }
                let mut receiver = subscription.receiver;
                while let Some(event) = receiver.recv().await {
                    if let Ok(line) = encode_line(&event) {
                        if out.send(line).is_err() {
                            break;
                        }
                    }
                }
            }));
        }
        if ok && request.method == METHOD_DAEMON_SHUTDOWN {
            daemon.shutdown.notify_one();
        }
    }

    for forwarder in forwarders {
        forwarder.abort();
    }
    drop(out_tx);
    let _ = writer.await;
}

fn send_line(out: &mpsc::UnboundedSender<String>, response: &Response) {
    if let Ok(line) = encode_line(response) {
        let _ = out.send(line);
    }
}

// -- dispatch -------------------------------------------------------------------------------

enum Dispatch {
    Reply(Value),
    Subscribe(Subscription),
}

impl From<Value> for Dispatch {
    fn from(value: Value) -> Self {
        Self::Reply(value)
    }
}

async fn dispatch(
    daemon: &Arc<Daemon>,
    request: &Request,
    hello_done: &mut bool,
) -> (Response, Option<Subscription>) {
    let id = request.id.clone();
    match handle_method(daemon, request, hello_done).await {
        Ok(Dispatch::Reply(value)) => (Response::ok(id, value), None),
        Ok(Dispatch::Subscribe(subscription)) => (Response::ok_empty(id), Some(subscription)),
        Err(err) => (Response::error(id, err), None),
    }
}

async fn handle_method(
    daemon: &Arc<Daemon>,
    request: &Request,
    hello_done: &mut bool,
) -> Result<Dispatch, IpcError> {
    match request.method.as_str() {
        METHOD_HELLO => {
            let params: HelloParamsIn = parse_params(request)?;
            hive_ipc::check_protocol(params.protocol)?;
            *hello_done = true;
            let result = HelloResult::current();
            Ok(json!(result).into())
        }
        METHOD_PROJECTS_LIST => Ok(projects_list(daemon)?.into()),
        METHOD_PROJECTS_ADD => Ok(projects_add(daemon, request)?.into()),
        METHOD_PROJECTS_REMOVE => Ok(projects_remove(daemon, request)?.into()),
        METHOD_SESSIONS_LIST => Ok(sessions_list(daemon, request)?.into()),
        METHOD_SESSIONS_CREATE => Ok(sessions_create(daemon, request).await?.into()),
        METHOD_SESSIONS_RESUME => Ok(sessions_resume(daemon, request).await?.into()),
        METHOD_SESSIONS_PROMPT => Ok(sessions_prompt(daemon, request).await?.into()),
        METHOD_SESSIONS_STEER => Ok(sessions_steer(daemon, request, false).await?.into()),
        METHOD_SESSIONS_FOLLOW_UP => Ok(sessions_steer(daemon, request, true).await?.into()),
        METHOD_SESSIONS_ABORT => Ok(sessions_abort(daemon, request).await?.into()),
        METHOD_SESSIONS_CLOSE => Ok(sessions_close(daemon, request)?.into()),
        METHOD_SESSIONS_MESSAGES => Ok(sessions_messages(daemon, request).await?.into()),
        METHOD_SESSIONS_SET_MODEL => Ok(sessions_set_model(daemon, request).await?.into()),
        METHOD_SESSIONS_SET_THINKING => Ok(sessions_set_thinking(daemon, request).await?.into()),
        METHOD_SESSIONS_RENAME => Ok(sessions_rename(daemon, request).await?.into()),
        METHOD_SESSIONS_UI_RESPONSE => Ok(sessions_ui_response(daemon, request)?.into()),
        METHOD_STATE_SNAPSHOT => Ok(state_snapshot(daemon)?.into()),
        METHOD_EVENTS_SUBSCRIBE => events_subscribe(daemon, request),
        METHOD_SUBS_STATUS => Ok(subs_status(daemon, request).await?.into()),
        METHOD_MODULES_LIST => Ok(modules_list(daemon).await?.into()),
        METHOD_MODULES_ITEMS => Ok(modules_items(daemon, request).await?.into()),
        METHOD_MODULES_ITEM => Ok(modules_item(daemon, request).await?.into()),
        METHOD_MODULES_ACT => Ok(modules_act(daemon, request).await?.into()),
        METHOD_MODULES_CONFIGURE => Ok(modules_configure(daemon, request).await?.into()),
        METHOD_NOTIFY_TEST => Ok(crate::notify_test(daemon).into()),
        METHOD_DAEMON_SHUTDOWN => Ok(json!({}).into()),
        other => {
            if is_known_method(other) {
                Err(IpcError::new(
                    hive_ipc::ErrorCode::NotImplemented,
                    format!("method `{other}` is not implemented yet"),
                ))
            } else {
                Err(IpcError::unknown_method(other))
            }
        }
    }
}

#[derive(Deserialize)]
struct HelloParamsIn {
    #[allow(dead_code)]
    client: String,
    #[allow(dead_code)]
    version: String,
    protocol: u32,
}

#[derive(Deserialize)]
struct PathParams {
    path: String,
}

#[derive(Deserialize)]
struct SessionsListParams {
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct CreateParams {
    project: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    initial_prompt: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    subscription: Option<String>,
}

#[derive(Deserialize)]
struct ResumeParams {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    pi_session_file: Option<String>,
}

#[derive(Deserialize)]
struct PromptParams {
    session_id: String,
    text: String,
    #[serde(default)]
    images: Option<Vec<Value>>,
}

#[derive(Deserialize)]
struct CloseParams {
    session_id: String,
    #[serde(default)]
    kill_process: Option<bool>,
}

#[derive(Deserialize)]
struct MessagesParams {
    session_id: String,
    #[serde(default)]
    #[allow(dead_code)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct SetModelParams {
    session_id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model_id: Option<String>,
}

#[derive(Deserialize)]
struct SetThinkingParams {
    session_id: String,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    level: Option<String>,
}

#[derive(Deserialize)]
struct RenameParams {
    session_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
struct UiResponseParams {
    session_id: String,
    request_id: String,
    #[serde(default)]
    answer: Value,
}

#[derive(Deserialize)]
struct SubscribeParams {
    #[serde(default)]
    since: Option<u64>,
}

#[derive(Deserialize)]
struct SubsStatusParams {
    #[serde(default)]
    refresh: bool,
}

fn parse_params<T: for<'de> Deserialize<'de>>(request: &Request) -> Result<T, IpcError> {
    serde_json::from_value(request.params.clone()).map_err(|err| {
        IpcError::invalid_request(format!("invalid params for `{}`: {err}", request.method))
    })
}

fn internal(err: impl std::fmt::Display) -> IpcError {
    IpcError::new(hive_ipc::ErrorCode::Internal, err.to_string())
}

fn live_session(daemon: &Arc<Daemon>, id: &str) -> Result<Arc<Session>, IpcError> {
    let session_id = SessionId::new(id);
    if let Some(session) = lock(&daemon.sessions).get(&session_id).cloned() {
        return Ok(session);
    }
    if lock(&daemon.pending_starts).contains_key(&session_id) {
        return Err(IpcError::invalid_request(format!(
            "session `{id}` is queued and has not started yet"
        )));
    }
    Err(IpcError::not_found(format!(
        "session `{id}` is not running"
    )))
}

fn summary_json(daemon: &Arc<Daemon>, id: &SessionId) -> Result<Value, IpcError> {
    match lock(&daemon.store).session(id).map_err(internal)? {
        Some(summary) => serde_json::to_value(&summary).map_err(internal),
        None => Err(IpcError::not_found(format!("session `{id}` not found"))),
    }
}

// -- modules --------------------------------------------------------------------------------

#[derive(Deserialize)]
struct ModuleItemsParams {
    module: String,
    #[serde(default)]
    filter: Option<Filter>,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
struct ModuleItemParams {
    module: String,
    id: String,
}

#[derive(Deserialize)]
struct ModuleConfigureParams {
    module: String,
    config: Value,
}

fn module_error_ipc(error: ModuleError) -> IpcError {
    match error {
        ModuleError::NotFound(message) => IpcError::not_found(message),
        ModuleError::Invalid(message) => IpcError::invalid_request(message),
        ModuleError::Rejected(message) => IpcError::new(hive_ipc::ErrorCode::Conflict, message),
        ModuleError::Unavailable(message) if message.contains("timed out") => {
            IpcError::new(hive_ipc::ErrorCode::Timeout, message)
        }
        ModuleError::Unavailable(message) | ModuleError::Failed(message) => {
            IpcError::new(hive_ipc::ErrorCode::Internal, message)
        }
    }
}

async fn modules_list(daemon: &Arc<Daemon>) -> Result<Value, IpcError> {
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || modules_list_sync(&daemon))
        .await
        .map_err(|err| internal(format!("modules.list task failed: {err}")))?
}

fn modules_list_sync(daemon: &Daemon) -> Result<Value, IpcError> {
    let mut modules = Vec::new();
    for info in daemon.module_host.list() {
        let capabilities = daemon
            .module_registry
            .get(&info.id)
            .map(|module| {
                let capabilities = module.capabilities();
                json!({
                    "items": capabilities.items,
                    "actions": capabilities.actions,
                    "refresh": capabilities.refresh,
                })
            })
            .unwrap_or_else(|| json!({"items": false, "actions": false, "refresh": false}));
        let health = match info.health {
            Health::Ready => json!("Ready"),
            Health::Unavailable(reason) => json!({"Unavailable": reason}),
        };
        modules.push(json!({
            "id": info.id,
            "version": info.version,
            "display_name": info.display_name,
            "enabled": info.enabled,
            "capabilities": capabilities,
            "health": health,
            "last_error": info.last_error,
        }));
    }
    Ok(Value::Array(modules))
}

async fn modules_items(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: ModuleItemsParams = parse_params(request)?;
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || modules_items_sync(&daemon, params))
        .await
        .map_err(|err| internal(format!("modules.items task failed: {err}")))?
}

fn modules_items_sync(daemon: &Daemon, params: ModuleItemsParams) -> Result<Value, IpcError> {
    let filter = params.filter.unwrap_or_default();
    let now = now_unix();
    let lookup = if params.refresh {
        daemon
            .module_cache
            .refresh_or_stale(&daemon.module_host, &params.module, &filter, now)
            .map_err(module_error_ipc)?
    } else {
        daemon
            .module_cache
            .items_or_fetch(&daemon.module_host, &params.module, &filter, now)
            .map_err(module_error_ipc)?
    };
    let items = serde_json::to_value(&lookup.items).map_err(internal)?;
    let error = lookup.error.as_ref().map(ToString::to_string);
    daemon.publish(
        event_names::MODULES_ITEMS_UPDATED,
        json!({
            "module": &params.module,
            "count": lookup.items.len(),
            "stale": lookup.stale,
        }),
    );
    Ok(json!({
        "module": &params.module,
        "items": items,
        "from_cache": lookup.from_cache,
        "stale": lookup.stale,
        "error": error,
    }))
}

async fn modules_item(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: ModuleItemParams = parse_params(request)?;
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || modules_item_sync(&daemon, params))
        .await
        .map_err(|err| internal(format!("modules.item task failed: {err}")))?
}

fn modules_item_sync(daemon: &Daemon, params: ModuleItemParams) -> Result<Value, IpcError> {
    let detail = daemon
        .module_host
        .call_describe(&params.module, &params.id, DEFAULT_TIMEOUT)
        .map_err(module_error_ipc)?;
    let actions = daemon
        .module_host
        .call_actions(&params.module, &detail.item, DEFAULT_TIMEOUT)
        .map_err(module_error_ipc)?;
    let detail = ItemDetail { actions, ..detail };
    serde_json::to_value(detail).map_err(internal)
}

#[derive(Deserialize)]
struct ModuleActParams {
    module: String,
    id: String,
    action: String,
    #[serde(default)]
    payload: Option<Value>,
    #[serde(default)]
    dry_run: bool,
}

fn action_outcome_json(outcome: &QueueOutcome) -> Result<Value, IpcError> {
    let status = if outcome.queued {
        "queued"
    } else {
        outcome.status.as_str()
    };
    let result = outcome
        .result
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(internal)?;
    Ok(json!({
        "module": outcome.module,
        "id": outcome.item_id,
        "item_id": outcome.item_id,
        "action": outcome.action,
        "status": status,
        "queued": outcome.queued,
        "audit_id": outcome.audit_id,
        "result": result,
        "error": outcome.error,
    }))
}

async fn modules_act(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: ModuleActParams = parse_params(request)?;
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || modules_act_sync(&daemon, params))
        .await
        .map_err(|err| internal(format!("modules.act task failed: {err}")))?
}

fn modules_act_sync(daemon: &Daemon, params: ModuleActParams) -> Result<Value, IpcError> {
    let mut payload = match params.payload {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(map)) => map,
        Some(other) => {
            return Err(IpcError::invalid_request(format!(
                "modules.act `payload` must be a JSON object, got {other}"
            )))
        }
    };
    for field in ["item_id", "itemId"] {
        if let Some(value) = payload.get(field) {
            match value.as_str() {
                Some(item_id) if item_id == params.id => {}
                Some(item_id) => {
                    return Err(IpcError::invalid_request(format!(
                        "modules.act payload `{field}` (`{item_id}`) does not match request `id` (`{}`)",
                        params.id
                    )));
                }
                None => {
                    return Err(IpcError::invalid_request(format!(
                        "modules.act payload `{field}` must be a string matching request `id`"
                    )));
                }
            }
        }
    }
    payload.insert("item_id".to_owned(), Value::String(params.id.clone()));
    let queued = QueuedAction::new(
        params.module,
        params.id,
        params.action,
        Value::Object(payload),
        params.dry_run,
    );

    let mut queue = lock(&daemon.action_queue);
    let now_ms = now_unix_ms();
    let _ = queue.drain(now_ms);
    let submitted = queue.submit(queued).map_err(module_error_ipc)?;
    if !submitted.queued {
        return action_outcome_json(&submitted);
    }
    let outcomes = queue.drain(now_ms);
    match outcomes.into_iter().next() {
        Some(outcome) => action_outcome_json(&outcome),
        None => action_outcome_json(&submitted),
    }
}

async fn modules_configure(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: ModuleConfigureParams = parse_params(request)?;
    let daemon = Arc::clone(daemon);
    tokio::task::spawn_blocking(move || modules_configure_sync(&daemon, params))
        .await
        .map_err(|err| internal(format!("modules.configure task failed: {err}")))?
}

fn modules_configure_sync(
    daemon: &Daemon,
    params: ModuleConfigureParams,
) -> Result<Value, IpcError> {
    let config: toml::Value = serde_json::from_value(params.config)
        .map_err(|err| IpcError::invalid_request(format!("invalid module config: {err}")))?;
    daemon
        .module_host
        .call_configure(&params.module, &config, DEFAULT_TIMEOUT)
        .map_err(module_error_ipc)?;
    Ok(json!({}))
}

// -- projects -------------------------------------------------------------------------------

fn project_json(project: &Project) -> Value {
    json!({
        "path": project.path.to_string_lossy(),
        "name": project.name,
        "added_at": project.added_at,
        "last_used": project.last_used_at,
        "valid": project.path.is_dir(),
    })
}

fn projects_list(daemon: &Arc<Daemon>) -> Result<Value, IpcError> {
    let projects = lock(&daemon.store).projects().map_err(internal)?;
    Ok(Value::Array(projects.iter().map(project_json).collect()))
}

fn projects_add(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: PathParams = parse_params(request)?;
    let path = hive_core::Paths::expand_tilde(&params.path);
    if !path.is_dir() {
        return Err(IpcError::invalid_request(format!(
            "project directory does not exist: {}",
            path.display()
        )));
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let project = Project {
        path: path.clone(),
        name,
        added_at: now_unix(),
        last_used_at: None,
    };
    lock(&daemon.store)
        .upsert_project(&project)
        .map_err(internal)?;
    Ok(project_json(&project))
}

fn projects_remove(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: PathParams = parse_params(request)?;
    let path = hive_core::Paths::expand_tilde(&params.path);
    lock(&daemon.store)
        .remove_project(&path.to_string_lossy())
        .map_err(internal)?;
    Ok(json!({}))
}

// -- sessions -------------------------------------------------------------------------------

fn sessions_list(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: SessionsListParams = parse_params(request)?;
    let state =
        match params.state.as_deref() {
            Some(text) => Some(text.parse::<SessionState>().map_err(|err| {
                IpcError::invalid_request(format!("invalid session state: {err}"))
            })?),
            None => None,
        };
    let filter = SessionFilter {
        project: params.project.map(|p| {
            hive_core::Paths::expand_tilde(&p)
                .to_string_lossy()
                .into_owned()
        }),
        state,
        limit: params.limit,
    };
    let sessions = lock(&daemon.store).sessions(&filter).map_err(internal)?;
    serde_json::to_value(&sessions).map_err(internal)
}

/// Parses the optional per-session subscription override: `"active"` or `"fallback"`.
fn parse_subscription_override(
    value: Option<&str>,
) -> Result<Option<SubscriptionChoice>, IpcError> {
    match value {
        None => Ok(None),
        Some("active") => Ok(Some(SubscriptionChoice::Active)),
        Some("fallback") => Ok(Some(SubscriptionChoice::Fallback)),
        Some(other) => Err(IpcError::invalid_request(format!(
            "invalid `subscription` `{other}`: expected `active` or `fallback`"
        ))),
    }
}

/// Role of a new session in the concurrency scheduler: planner presets are `Planner`.
fn session_role(preset: Option<&str>) -> Role {
    match preset {
        Some("planner") | Some("planner-zai") => Role::Planner,
        _ => Role::Coder,
    }
}

/// Subscription availability flags `(active_available, fallback_available)` for the scheduler.
///
/// Policy: unknown or missing subscription information defaults to available so a first run
/// without `~/.pi/agent` never blocks sessions. A subscription is treated as unavailable only
/// when it is positively known (the pi agent files name its provider) and the daemon quota log
/// has a recent quota error for that provider. In v1 the scheduler's choice is routing metadata
/// only: the daemon does not auto-switch the session model (ADR 8, spec §10).
fn subscription_availability(daemon: &Daemon, now: i64) -> (bool, bool) {
    let agent_dir = hive_core::Paths::expand_tilde(&daemon.config.pi.agent_dir);
    let subs = load_from_agent_dir(&agent_dir);
    let quota = lock(&daemon.quota_log);
    let available = |subscription: Option<&hive_core::subs::Subscription>| match subscription {
        Some(subscription) => !quota.has_recent_quota_error(&subscription.provider, now),
        None => true,
    };
    (
        available(subs.active.as_ref()),
        available(subs.fallback.as_ref()),
    )
}

fn pi_binary(daemon: &Daemon) -> PathBuf {
    daemon
        .options
        .pi_bin
        .clone()
        .unwrap_or_else(|| PathBuf::from(&daemon.config.pi.binary))
}

fn pi_extra_args(daemon: &Daemon) -> Vec<String> {
    if daemon.options.pi_extra_args.is_empty() {
        daemon.config.pi.extra_args.clone()
    } else {
        daemon.options.pi_extra_args.clone()
    }
}

/// Releases the concurrency slot held by `finished_id` and starts the next queued session.
///
/// Skipped queue entries (cancelled or closed while queued, so they have no pending spawn data)
/// are released in turn so the slot passes on to the next queued request.
fn release_slot_and_maybe_start_next(daemon: &Arc<Daemon>, finished_id: &SessionId) {
    let mut releasing = finished_id.clone();
    loop {
        let Some(start) = lock(&daemon.scheduler).on_finished(&releasing) else {
            break;
        };
        let start_id = start.id;
        let Some(pending) = lock(&daemon.pending_starts).remove(&start_id) else {
            // No spawn data: the session was closed while queued; keep draining.
            releasing = start_id;
            continue;
        };
        let daemon = Arc::clone(daemon);
        tokio::spawn(async move {
            if let Err(err) = start_queued_session(&daemon, &start_id, pending).await {
                daemon.log(
                    "warn",
                    &format!("cannot start queued session {}: {err}", start_id.as_str()),
                );
            }
        });
        break;
    }
}

/// Spawns a previously queued session and runs the same handshake and initial prompt sequence
/// as a fresh `sessions.create`, moving it `Queued -> Starting -> Idle -> Running`.
///
/// Re-reads the store row before touching anything: the session may have been closed (or
/// otherwise cancelled) after the scheduler granted it a slot, in which case the slot is
/// released again and nothing is spawned. The check and `Starting` transition run under
/// `queued_start_gate`, which `sessions_close` also takes, so a closed queued session is never
/// spawned afterwards.
async fn start_queued_session(
    daemon: &Arc<Daemon>,
    id: &SessionId,
    pending: PendingStart,
) -> Result<(), String> {
    let session = {
        let gate = lock(&daemon.queued_start_gate);
        let stored = {
            let store = lock(&daemon.store);
            store.session(id)
        };
        let stored = match stored {
            Ok(stored) => stored,
            Err(err) => {
                let message = format!("cannot read queued session state: {err}");
                persist_state(daemon, id, SessionState::Error, Some(&message));
                publish_state(daemon, id, SessionState::Error);
                return Err(message);
            }
        };
        if !stored.is_some_and(|summary| summary.state == SessionState::Queued) {
            // Closed or cancelled while queued: never spawn pi and pass the granted slot on.
            drop(gate);
            release_slot_and_maybe_start_next(daemon, id);
            return Ok(());
        }
        persist_state(daemon, id, SessionState::Starting, None);
        publish_state(daemon, id, SessionState::Starting);

        let spawn_options = SpawnOptions {
            binary: pi_binary(daemon),
            cwd: pending.project_path,
            session_id: Some(id.as_str().to_owned()),
            session_file: None,
            name: pending.name,
            model: pending.model,
            provider: None,
            thinking: pending.thinking,
            preset: pending.preset,
            session_dir: None,
            extra_args: pi_extra_args(daemon),
        };
        let session = match supervisor::start(id.clone(), &spawn_options, daemon.updates.clone()) {
            Ok(session) => session,
            Err(err) => {
                let message = format!("cannot spawn pi: {err}");
                persist_state(daemon, id, SessionState::Error, Some(&message));
                publish_state(daemon, id, SessionState::Error);
                return Err(message);
            }
        };
        lock(&daemon.launched_from_ui).insert(id.clone());
        lock(&daemon.ended_sessions).remove(id);
        lock(&daemon.sessions).insert(id.clone(), Arc::clone(&session));
        session
    };

    let handshake = match session.request(Command::GetState, PI_REQUEST_TIMEOUT).await {
        Ok(handshake) => handshake,
        Err(err) => {
            let message = format!("pi did not answer get_state: {err}");
            session.set_state(SessionState::Error);
            persist_state(daemon, id, SessionState::Error, Some(&message));
            publish_state(daemon, id, SessionState::Error);
            return Err(message);
        }
    };
    let handshake_saved = {
        let store = lock(&daemon.store);
        match store.session(id) {
            Ok(Some(mut summary)) => {
                summary.pi_session_id = handshake
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                summary.pi_session_file = handshake
                    .get("sessionFile")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                summary.state = SessionState::Idle;
                summary.updated_at = now_unix();
                store
                    .update_session(&summary)
                    .map_err(|err| err.to_string())
            }
            Ok(None) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    };
    if let Err(err) = handshake_saved {
        let message = format!("cannot persist queued session handshake: {err}");
        session.set_state(SessionState::Error);
        persist_state(daemon, id, SessionState::Error, Some(&message));
        publish_state(daemon, id, SessionState::Error);
        return Err(message);
    }
    if session.set_state(SessionState::Idle) {
        publish_state(daemon, id, SessionState::Idle);
    }

    if let Some(prompt) = pending.initial_prompt.filter(|text| !text.is_empty()) {
        if session.set_state(SessionState::Running) {
            persist_state(daemon, id, SessionState::Running, None);
            publish_state(daemon, id, SessionState::Running);
        }
        if let Err(err) = session
            .request(Command::prompt(prompt), PI_REQUEST_TIMEOUT)
            .await
        {
            let message = format!("pi rejected prompt: {err}");
            session.set_state(SessionState::Error);
            persist_state(daemon, id, SessionState::Error, Some(&message));
            publish_state(daemon, id, SessionState::Error);
            return Err(message);
        }
    }
    Ok(())
}

async fn sessions_create(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: CreateParams = parse_params(request)?;
    let override_choice = parse_subscription_override(params.subscription.as_deref())?;
    let project_path = hive_core::Paths::expand_tilde(&params.project);
    if !project_path.is_dir() {
        return Err(IpcError::invalid_request(format!(
            "project directory does not exist: {}",
            project_path.display()
        )));
    }
    let now = now_unix();
    let project_path_str = project_path.to_string_lossy().into_owned();
    {
        let store = lock(&daemon.store);
        if store
            .project(&project_path_str)
            .map_err(internal)?
            .is_none()
        {
            let name = project_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| project_path_str.clone());
            store
                .upsert_project(&Project {
                    path: project_path.clone(),
                    name,
                    added_at: now,
                    last_used_at: None,
                })
                .map_err(internal)?;
        }
    }

    let model = params
        .model
        .clone()
        .unwrap_or_else(|| daemon.config.general.default_model.clone());
    let thinking = params
        .thinking
        .clone()
        .unwrap_or_else(|| daemon.config.general.default_thinking.clone());
    let id = new_session_id();

    let role = session_role(params.preset.as_deref());
    let (active_available, fallback_available) = subscription_availability(daemon, now);
    let decision = lock(&daemon.scheduler).submit(
        SessionRequest {
            id: id.clone(),
            role,
            override_choice,
        },
        active_available,
        fallback_available,
    );

    let queued = matches!(decision, Decision::Queue);
    let state = if queued {
        SessionState::Queued
    } else {
        SessionState::Starting
    };
    let summary = SessionSummary {
        id: id.clone(),
        project_path: project_path.clone(),
        title: params.name.clone(),
        preset: params.preset.clone(),
        model: Some(model.clone()),
        thinking: Some(thinking.clone()),
        state,
        pi_session_id: None,
        pi_session_file: None,
        created_at: now,
        updated_at: now,
        ended_at: None,
        last_error: None,
    };
    let inserted = {
        let store = lock(&daemon.store);
        let result = store.insert_session(&summary).map_err(internal);
        if result.is_ok() {
            let _ = store.touch_project(&project_path_str, now);
        }
        result
    };
    if let Err(err) = inserted {
        if queued {
            lock(&daemon.scheduler).cancel(&id);
        } else {
            release_slot_and_maybe_start_next(daemon, &id);
        }
        return Err(err);
    }
    daemon.publish(event_names::SESSIONS_CREATED, json!({"session": summary}));

    if queued {
        lock(&daemon.pending_starts).insert(
            id.clone(),
            PendingStart {
                project_path,
                name: params.name,
                model: Some(model),
                thinking: Some(thinking),
                preset: params.preset,
                initial_prompt: params.initial_prompt,
            },
        );
        publish_state(daemon, &id, SessionState::Queued);
        return summary_json(daemon, &id);
    }

    lock(&daemon.launched_from_ui).insert(id.clone());
    let spawn_options = SpawnOptions {
        binary: pi_binary(daemon),
        cwd: project_path,
        session_id: Some(id.as_str().to_owned()),
        session_file: None,
        name: params.name,
        model: Some(model),
        provider: None,
        thinking: Some(thinking),
        preset: params.preset,
        session_dir: None,
        extra_args: pi_extra_args(daemon),
    };
    let session = match supervisor::start(id.clone(), &spawn_options, daemon.updates.clone()) {
        Ok(session) => session,
        Err(err) => {
            release_slot_and_maybe_start_next(daemon, &id);
            return Err(internal(format!("cannot spawn pi: {err}")));
        }
    };
    lock(&daemon.sessions).insert(id.clone(), Arc::clone(&session));
    publish_state(daemon, &id, SessionState::Starting);

    let handshake = match session.request(Command::GetState, PI_REQUEST_TIMEOUT).await {
        Ok(handshake) => handshake,
        Err(err) => {
            let message = format!("pi did not answer get_state: {err}");
            session.set_state(SessionState::Error);
            persist_state(daemon, &id, SessionState::Error, Some(&message));
            publish_state(daemon, &id, SessionState::Error);
            return Err(internal(message));
        }
    };
    {
        let store = lock(&daemon.store);
        if let Ok(Some(mut summary)) = store.session(&id) {
            summary.pi_session_id = handshake
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            summary.pi_session_file = handshake
                .get("sessionFile")
                .and_then(Value::as_str)
                .map(PathBuf::from);
            summary.state = SessionState::Idle;
            summary.updated_at = now_unix();
            store.update_session(&summary).map_err(internal)?;
        }
    }
    if session.set_state(SessionState::Idle) {
        publish_state(daemon, &id, SessionState::Idle);
    }

    if let Some(prompt) = params.initial_prompt.filter(|text| !text.is_empty()) {
        if session.set_state(SessionState::Running) {
            persist_state(daemon, &id, SessionState::Running, None);
            publish_state(daemon, &id, SessionState::Running);
        }
        if let Err(err) = session
            .request(Command::prompt(prompt), PI_REQUEST_TIMEOUT)
            .await
        {
            session.set_state(SessionState::Error);
            persist_state(daemon, &id, SessionState::Error, Some(&err.to_string()));
            publish_state(daemon, &id, SessionState::Error);
            return Err(internal(format!("pi rejected prompt: {err}")));
        }
    }

    summary_json(daemon, &id)
}

async fn sessions_resume(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: ResumeParams = parse_params(request)?;
    let summary = if let Some(id) = &params.session_id {
        lock(&daemon.store)
            .session(&SessionId::new(id.clone()))
            .map_err(internal)?
    } else if let Some(file) = &params.pi_session_file {
        lock(&daemon.store)
            .sessions(&SessionFilter::default())
            .map_err(internal)?
            .into_iter()
            .find(|summary| {
                summary
                    .pi_session_file
                    .as_ref()
                    .is_some_and(|path| path.to_string_lossy() == file.as_str())
            })
    } else {
        return Err(IpcError::invalid_request(
            "sessions.resume needs `session_id` or `pi_session_file`",
        ));
    }
    .ok_or_else(|| IpcError::not_found("session not found"))?;

    if lock(&daemon.sessions).contains_key(&summary.id) {
        return summary_json(daemon, &summary.id);
    }
    // Resume obeys the same concurrency limit as `sessions.create`: the resumed session must
    // hold a scheduler slot before pi is spawned, otherwise it could push the number of running
    // sessions over `max_concurrent_sessions`. If it is not already active, clear any stale
    // queue bookkeeping for it and submit it now; when no slot is available return a readable
    // error and leave the stored row untouched.
    if !lock(&daemon.scheduler).is_active(&summary.id) {
        lock(&daemon.pending_starts).remove(&summary.id);
        lock(&daemon.scheduler).cancel(&summary.id);
        let role = session_role(summary.preset.as_deref());
        let now = now_unix();
        let (active_available, fallback_available) = subscription_availability(daemon, now);
        let decision = lock(&daemon.scheduler).submit(
            SessionRequest {
                id: summary.id.clone(),
                role,
                override_choice: None,
            },
            active_available,
            fallback_available,
        );
        match decision {
            Decision::Start(_) => {}
            Decision::Queue => {
                lock(&daemon.scheduler).cancel(&summary.id);
                return Err(IpcError::invalid_request(
                    "concurrency limit reached: cannot resume session while the limit is full; retry later",
                ));
            }
        }
    } else {
        lock(&daemon.pending_starts).remove(&summary.id);
    }

    let (provider, _model_id) = split_model(summary.model.as_deref());
    let spawn_options = SpawnOptions {
        binary: pi_binary(daemon),
        cwd: summary.project_path.clone(),
        session_id: Some(summary.id.as_str().to_owned()),
        session_file: summary.pi_session_file.clone(),
        name: summary.title.clone(),
        model: summary.model.clone(),
        provider,
        thinking: summary.thinking.clone(),
        preset: summary.preset.clone(),
        session_dir: None,
        extra_args: pi_extra_args(daemon),
    };
    let session =
        match supervisor::start(summary.id.clone(), &spawn_options, daemon.updates.clone()) {
            Ok(session) => session,
            Err(err) => {
                release_slot_and_maybe_start_next(daemon, &summary.id);
                return Err(internal(format!("cannot spawn pi: {err}")));
            }
        };
    lock(&daemon.launched_from_ui).insert(summary.id.clone());
    lock(&daemon.ended_sessions).remove(&summary.id);
    lock(&daemon.sessions).insert(summary.id.clone(), Arc::clone(&session));
    if session.set_state(SessionState::Starting) {
        publish_state(daemon, &summary.id, SessionState::Starting);
    }

    let handshake = match session.request(Command::GetState, PI_REQUEST_TIMEOUT).await {
        Ok(handshake) => handshake,
        Err(err) => {
            let message = format!("pi did not answer get_state: {err}");
            session.set_state(SessionState::Error);
            persist_state(daemon, &summary.id, SessionState::Error, Some(&message));
            publish_state(daemon, &summary.id, SessionState::Error);
            return Err(internal(message));
        }
    };
    {
        let store = lock(&daemon.store);
        let _ = store.update_session_state(&summary.id, SessionState::Idle, now_unix());
        if let Ok(Some(mut updated)) = store.session(&summary.id) {
            if updated.pi_session_file.is_none() {
                updated.pi_session_file = handshake
                    .get("sessionFile")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
            }
            if updated.pi_session_id.is_none() {
                updated.pi_session_id = handshake
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            updated.updated_at = now_unix();
            let _ = store.update_session(&updated);
        }
    }
    session.set_state(SessionState::Idle);
    publish_state(daemon, &summary.id, SessionState::Idle);
    summary_json(daemon, &summary.id)
}

async fn sessions_prompt(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: PromptParams = parse_params(request)?;
    if params.text.trim().is_empty() {
        return Err(IpcError::invalid_request("prompt text is empty"));
    }
    let session = live_session(daemon, &params.session_id)?;
    let id = SessionId::new(params.session_id.clone());
    if !lock(&daemon.scheduler).is_active(&id) {
        let role = {
            let summary = lock(&daemon.store)
                .session(&id)
                .map_err(internal)?
                .ok_or_else(|| {
                    IpcError::not_found(format!("session `{}` not found", params.session_id))
                })?;
            session_role(summary.preset.as_deref())
        };
        let now = now_unix();
        let (active_available, fallback_available) = subscription_availability(daemon, now);
        let decision = lock(&daemon.scheduler).submit(
            SessionRequest {
                id: id.clone(),
                role,
                override_choice: None,
            },
            active_available,
            fallback_available,
        );
        if matches!(decision, Decision::Queue) {
            // Reject without queueing the prompt or touching the session state.
            lock(&daemon.scheduler).cancel(&id);
            return Err(IpcError::invalid_request(
                "concurrency limit reached: session stays idle; retry later",
            ));
        }
    }
    if session.state() != SessionState::Running && session.set_state(SessionState::Running) {
        persist_state(daemon, &id, SessionState::Running, None);
        publish_state(daemon, &id, SessionState::Running);
    }
    session
        .request(
            Command::Prompt {
                message: params.text,
                images: params.images,
            },
            PI_REQUEST_TIMEOUT,
        )
        .await
        .map_err(|err| {
            session.set_state(SessionState::Error);
            persist_state(daemon, &id, SessionState::Error, Some(&err.to_string()));
            publish_state(daemon, &id, SessionState::Error);
            internal(format!("pi rejected prompt: {err}"))
        })?;
    Ok(json!({}))
}

async fn sessions_steer(
    daemon: &Arc<Daemon>,
    request: &Request,
    follow_up: bool,
) -> Result<Value, IpcError> {
    let params: PromptParams = parse_params(request)?;
    let session = live_session(daemon, &params.session_id)?;
    let command = if follow_up {
        Command::FollowUp {
            message: params.text,
            images: params.images,
        }
    } else {
        Command::Steer {
            message: params.text,
            images: params.images,
        }
    };
    session
        .request(command, PI_REQUEST_TIMEOUT)
        .await
        .map_err(|err| internal(format!("pi rejected command: {err}")))?;
    Ok(json!({}))
}

async fn sessions_abort(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    struct AbortParams {
        session_id: String,
    }
    let params: AbortParams = parse_params(request)?;
    let session = live_session(daemon, &params.session_id)?;
    let id = SessionId::new(params.session_id);
    session
        .request(Command::Abort, PI_REQUEST_TIMEOUT)
        .await
        .map_err(|err| internal(format!("pi rejected abort: {err}")))?;
    if !session.state().is_terminal() && session.set_state(SessionState::Stopped) {
        persist_state(daemon, &id, SessionState::Stopped, None);
        publish_state(daemon, &id, SessionState::Stopped);
    }
    Ok(json!({}))
}

fn sessions_close(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: CloseParams = parse_params(request)?;
    // Serializes closing a queued row with `start_queued_session` claiming it for spawn.
    let _queued_start_gate = lock(&daemon.queued_start_gate);
    let id = SessionId::new(params.session_id.clone());
    let session = lock(&daemon.sessions).remove(&id);
    if let Some(session) = session {
        let signal = if params.kill_process == Some(true) {
            libc::SIGKILL
        } else {
            libc::SIGTERM
        };
        session.signal_group(signal);
        let current = session.state();
        if !current.is_terminal() {
            let ts = now_unix();
            session.set_state(SessionState::Stopped);
            persist_state(daemon, &id, SessionState::Stopped, None);
            remember_ended_session(daemon, &id, SessionState::Stopped, ts);
            publish_state(daemon, &id, SessionState::Stopped);
        } else {
            let since = lock(&daemon.session_since)
                .get(&id)
                .copied()
                .unwrap_or_else(now_unix);
            remember_ended_session(daemon, &id, current, since);
            daemon.schedule_status_flush();
        }
        prune_session_tracking(daemon, &id);
    } else {
        let existing = lock(&daemon.store).session(&id).map_err(internal)?;
        let Some(existing) = existing else {
            return Err(IpcError::not_found(format!(
                "session `{}` not found",
                params.session_id
            )));
        };
        // A queued session has no live process and holds no concurrency slot: drop its pending
        // spawn data and remove it from the scheduler queue so it can never start later.
        let pending = lock(&daemon.pending_starts).remove(&id);
        let cancelled = lock(&daemon.scheduler).cancel(&id);
        if pending.is_some() || cancelled || existing.state == SessionState::Queued {
            let ts = now_unix();
            persist_state(daemon, &id, SessionState::Stopped, None);
            remember_ended_session(daemon, &id, SessionState::Stopped, ts);
            publish_state(daemon, &id, SessionState::Stopped);
        }
    }
    daemon.publish(
        event_names::SESSIONS_REMOVED,
        json!({"session_id": id.as_str()}),
    );
    Ok(json!({}))
}

async fn sessions_messages(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: MessagesParams = parse_params(request)?;
    let id = SessionId::new(params.session_id.clone());
    if let Ok(session) = live_session(daemon, &params.session_id) {
        let data = session
            .request(Command::GetMessages, PI_REQUEST_TIMEOUT)
            .await
            .map_err(|err| internal(format!("pi rejected get_messages: {err}")))?;
        return Ok(data);
    }
    if lock(&daemon.store)
        .session(&id)
        .map_err(internal)?
        .is_some()
    {
        return Ok(json!({"messages": []}));
    }
    Err(IpcError::not_found(format!(
        "session `{}` not found",
        params.session_id
    )))
}

async fn sessions_set_model(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: SetModelParams = parse_params(request)?;
    let session = live_session(daemon, &params.session_id)?;
    let (provider, model_id) = match (params.provider, params.model_id, params.model) {
        (Some(provider), Some(model_id), _) => (provider, model_id),
        (_, _, Some(model)) => {
            let (provider, model_id) = model
                .split_once('/')
                .ok_or_else(|| IpcError::invalid_request("`model` must be `provider/model`"))?;
            (provider.to_owned(), model_id.to_owned())
        }
        _ => {
            return Err(IpcError::invalid_request(
                "sessions.set_model needs `model` or `provider` + `model_id`",
            ))
        }
    };
    session
        .request(
            Command::set_model(provider.clone(), model_id.clone()),
            PI_REQUEST_TIMEOUT,
        )
        .await
        .map_err(|err| internal(format!("pi rejected set_model: {err}")))?;
    let id = SessionId::new(params.session_id);
    update_summary(daemon, &id, |summary| {
        summary.model = Some(format!("{provider}/{model_id}"));
    })?;
    summary_json(daemon, &id)
}

async fn sessions_set_thinking(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: SetThinkingParams = parse_params(request)?;
    let level = params
        .thinking
        .or(params.level)
        .ok_or_else(|| IpcError::invalid_request("sessions.set_thinking needs `thinking`"))?;
    let session = live_session(daemon, &params.session_id)?;
    session
        .request(
            Command::set_thinking_level(level.clone()),
            PI_REQUEST_TIMEOUT,
        )
        .await
        .map_err(|err| internal(format!("pi rejected set_thinking_level: {err}")))?;
    let id = SessionId::new(params.session_id);
    update_summary(daemon, &id, |summary| {
        summary.thinking = Some(level);
    })?;
    summary_json(daemon, &id)
}

async fn sessions_rename(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: RenameParams = parse_params(request)?;
    let name = params
        .name
        .or(params.title)
        .ok_or_else(|| IpcError::invalid_request("sessions.rename needs `name`"))?;
    let session = live_session(daemon, &params.session_id)?;
    session
        .request(Command::set_session_name(name.clone()), PI_REQUEST_TIMEOUT)
        .await
        .map_err(|err| internal(format!("pi rejected set_session_name: {err}")))?;
    let id = SessionId::new(params.session_id);
    update_summary(daemon, &id, |summary| {
        summary.title = Some(name);
    })?;
    summary_json(daemon, &id)
}

fn sessions_ui_response(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: UiResponseParams = parse_params(request)?;
    let request_id = params.request_id;
    let response = ui_response_from_answer(&request_id, &params.answer)?;
    let session_id = SessionId::new(params.session_id.clone());
    let session = live_session(daemon, &params.session_id)?;
    if !session.answer_ui_request(&request_id, response.clone()) {
        return Err(IpcError::invalid_request(format!(
            "extension UI request `{request_id}` is not pending (expired, unknown or already answered)"
        )));
    }
    let still_live = || {
        lock(&daemon.sessions)
            .get(&session_id)
            .is_some_and(|live| Arc::ptr_eq(live, &session))
    };
    if !still_live() {
        return Err(IpcError::not_found(format!(
            "session `{}` is not running",
            params.session_id
        )));
    }
    // Publish the transition before answering pi so a fast `agent_settled` cannot race ahead
    // of `waiting_user -> running`.
    if session.set_running_if_ui_idle() {
        persist_state(daemon, &session_id, SessionState::Running, None);
        publish_state(daemon, &session_id, SessionState::Running);
    }
    if !still_live() {
        return Err(IpcError::not_found(format!(
            "session `{}` is not running",
            params.session_id
        )));
    }
    session.respond_ui(&response).map_err(|err| {
        daemon.log(
            "warn",
            &format!(
                "cannot answer extension UI request session={} id={request_id}: {err}",
                session_id.as_str()
            ),
        );
        internal(format!("cannot answer extension UI request: {err}"))
    })?;
    Ok(json!({}))
}

fn ui_response_from_answer(
    request_id: &str,
    answer: &Value,
) -> Result<ExtensionUiResponse, IpcError> {
    if let Some(confirmed) = answer.get("confirmed").and_then(Value::as_bool) {
        Ok(ExtensionUiResponse::confirmed(
            request_id.to_owned(),
            confirmed,
        ))
    } else if answer.get("cancelled").and_then(Value::as_bool) == Some(true) {
        Ok(ExtensionUiResponse::cancelled(request_id.to_owned()))
    } else if let Some(value) = answer.get("value") {
        Ok(ExtensionUiResponse::value(
            request_id.to_owned(),
            value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string()),
        ))
    } else if let Some(text) = answer.as_str() {
        Ok(ExtensionUiResponse::value(request_id.to_owned(), text))
    } else {
        Err(IpcError::invalid_request(format!(
            "invalid `answer` for extension UI request `{request_id}`: expected a string or an object with `confirmed`, `cancelled` or `value`"
        )))
    }
}

/// Spec §10 / T14: active/fallback subscriptions, provider readiness and the 24 h quota log.
///
/// The blocking `pi auth check` subprocess runs on a cloned cache in `spawn_blocking` so the
/// `subs_cache` mutex is not held across it; the updated cache is written back afterwards. A
/// concurrent `subs.status` may overwrite the other's readiness cache, which is acceptable for
/// the display-only TTL cache; a slow check delays only this request.
async fn subs_status(daemon: &Arc<Daemon>, request: &Request) -> Result<Value, IpcError> {
    let params: SubsStatusParams = parse_params(request)?;
    let now = now_unix();
    let checker = PiAuthCheck::new(auth_check_binary(daemon));
    let mut cache = lock(&daemon.subs_cache).clone();
    let (cache, status) = tokio::task::spawn_blocking(move || {
        let status = cache.status(params.refresh, now, &checker);
        (cache, status)
    })
    .await
    .map_err(|err| internal(format!("subs auth check task failed: {err}")))?;
    *lock(&daemon.subs_cache) = cache;

    let quota_errors = lock(&daemon.quota_log).errors_since(now);
    let providers: Vec<Value> = status
        .readiness
        .iter()
        .map(|provider| {
            json!({
                "provider": provider.provider,
                "readiness": provider.readiness.as_str(),
                "reason": provider.reason,
            })
        })
        .collect();
    Ok(json!({
        "active": status.active,
        "fallback": status.fallback,
        "checked_at": status.checked_at,
        "providers": providers,
        "quota_errors": quota_errors,
    }))
}

fn auth_check_binary(daemon: &Daemon) -> PathBuf {
    daemon
        .options
        .pi_bin
        .clone()
        .unwrap_or_else(|| hive_core::Paths::expand_tilde(&daemon.config.pi.binary))
}

fn state_snapshot(daemon: &Arc<Daemon>) -> Result<Value, IpcError> {
    // Read the bus cursor before the store: a state persisted and published while the snapshot
    // is being built then has `seq > snapshot seq`, so `subscribe(Some(seq))` replays it
    // (at-least-once; re-applying a state event is idempotent).
    let seq = lock(&daemon.bus).latest_seq();
    let projects = projects_list(daemon)?;
    let sessions = lock(&daemon.store)
        .sessions(&SessionFilter::default())
        .map_err(internal)?;
    let mut counts = StatusCounts {
        running: 0,
        waiting: 0,
        error: 0,
        queued: 0,
    };
    for session in &sessions {
        // `Compacting` is a flag on top of a run, so it counts as running.
        match session.state {
            SessionState::Running | SessionState::Compacting => counts.running += 1,
            SessionState::WaitingUser => counts.waiting += 1,
            SessionState::Error => counts.error += 1,
            SessionState::Queued => counts.queued += 1,
            _ => {}
        }
    }
    Ok(json!({
        "projects": projects,
        "sessions": sessions,
        "counts": counts,
        "seq": seq,
        "daemon_version": hive_ipc::DAEMON_VERSION,
        "protocol": PROTOCOL_VERSION,
    }))
}

fn events_subscribe(daemon: &Arc<Daemon>, request: &Request) -> Result<Dispatch, IpcError> {
    let params: SubscribeParams = parse_params(request)?;
    let (replay, receiver) = lock(&daemon.bus).subscribe(params.since)?;
    Ok(Dispatch::Subscribe(Subscription { replay, receiver }))
}

fn update_summary(
    daemon: &Arc<Daemon>,
    id: &SessionId,
    update: impl FnOnce(&mut SessionSummary),
) -> Result<(), IpcError> {
    let store = lock(&daemon.store);
    if let Some(mut summary) = store.session(id).map_err(internal)? {
        update(&mut summary);
        summary.updated_at = now_unix();
        store.update_session(&summary).map_err(internal)?;
        daemon.publish(event_names::SESSIONS_UPDATED, json!({"session": summary}));
    }
    Ok(())
}

fn split_model(model: Option<&str>) -> (Option<String>, Option<String>) {
    match model.and_then(|model| model.split_once('/')) {
        Some((provider, model_id)) => (Some(provider.to_owned()), Some(model_id.to_owned())),
        None => (None, None),
    }
}

fn new_session_id() -> SessionId {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    SessionId::new(format!("{nanos:x}-{:x}-{counter:x}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor;
    use hive_core::SessionSummary;
    use hive_pi::ui::ExtensionUiRequest;
    use hive_pi::Event as PiEvent;
    use hive_testkit::{binary_path, scenario_path, SandboxEnv};

    #[test]
    fn stale_updates_from_replaced_pid_leave_new_session_untouched() {
        let env = SandboxEnv::new();
        let options = DaemonOptions {
            socket_path: Some(env.socket_file()),
            db_path: Some(env.db_file()),
            pi_bin: Some(binary_path().expect("fake-pi binary")),
            pi_extra_args: Vec::new(),
        };
        let (daemon, _updates_rx) = Daemon::new(options).expect("daemon");
        let id = SessionId::new("replaced-session");
        let now = now_unix();
        let summary = SessionSummary {
            id: id.clone(),
            project_path: env.root().to_path_buf(),
            title: None,
            preset: None,
            model: Some("fake/model".to_owned()),
            thinking: Some("high".to_owned()),
            state: SessionState::Running,
            pi_session_id: None,
            pi_session_file: None,
            created_at: now,
            updated_at: now,
            ended_at: None,
            last_error: None,
        };
        lock(&daemon.store)
            .upsert_project(&Project {
                path: env.root().to_path_buf(),
                name: "replaced".to_owned(),
                added_at: now,
                last_used_at: None,
            })
            .expect("insert project");
        lock(&daemon.store)
            .insert_session(&summary)
            .expect("insert session");
        let spawn_options = SpawnOptions {
            binary: binary_path().expect("fake-pi binary"),
            cwd: env.root().to_path_buf(),
            session_id: Some(id.as_str().to_owned()),
            model: Some("fake/model".to_owned()),
            thinking: Some("high".to_owned()),
            extra_args: vec![
                "--scenario".to_owned(),
                scenario_path("session_history")
                    .to_string_lossy()
                    .into_owned(),
            ],
            ..SpawnOptions::default()
        };
        let old =
            supervisor::start(id.clone(), &spawn_options, daemon.updates.clone()).expect("old pi");
        let new =
            supervisor::start(id.clone(), &spawn_options, daemon.updates.clone()).expect("new pi");
        assert_ne!(old.pid(), new.pid());
        new.set_state(SessionState::Running);
        lock(&daemon.sessions).insert(id.clone(), Arc::clone(&new));
        let seq_before = lock(&daemon.bus).latest_seq();

        let outcome = on_pi_event(
            &daemon,
            &id,
            old.pid(),
            PiEvent::AgentSettled { aborted: false },
        );
        assert_eq!(outcome, UpdateOutcome::Stale);
        assert_eq!(new.state(), SessionState::Running);
        assert_eq!(lock(&daemon.bus).latest_seq(), seq_before);
        assert!(lock(&daemon.ended_sessions).is_empty());
        assert!(lock(&daemon.store)
            .events_for_session(&id, None)
            .expect("events")
            .is_empty());

        let outcome = on_ui_request(
            &daemon,
            &id,
            old.pid(),
            ExtensionUiRequest::new("ui-old", "confirm"),
        );
        assert_eq!(outcome, UpdateOutcome::Stale);
        assert_eq!(new.ui_pending_len(), 0);
        assert_eq!(new.state(), SessionState::Running);
        assert_eq!(lock(&daemon.bus).latest_seq(), seq_before);

        let outcome = on_exit(&daemon, &id, old.pid(), Some(0), vec!["stale".to_owned()]);
        assert_eq!(outcome, UpdateOutcome::Stale);
        assert!(lock(&daemon.sessions)
            .get(&id)
            .is_some_and(|live| live.pid() == new.pid()));
        assert_eq!(new.state(), SessionState::Running);
        assert!(lock(&daemon.ended_sessions).is_empty());
        assert_eq!(
            lock(&daemon.store)
                .session(&id)
                .expect("store session")
                .expect("session row")
                .state,
            SessionState::Running
        );
        assert_eq!(lock(&daemon.bus).latest_seq(), seq_before);

        let outcome = on_pi_event(
            &daemon,
            &id,
            new.pid(),
            PiEvent::AgentSettled { aborted: false },
        );
        assert_eq!(outcome, UpdateOutcome::Applied);
        assert_eq!(new.state(), SessionState::Done);
        assert!(lock(&daemon.bus).latest_seq() > seq_before);

        old.signal_group(libc::SIGKILL);
        new.signal_group(libc::SIGKILL);
        daemon.shutdown_worker();
    }
}
