//! Automatic session titles generated from the first pi user message.
//!
//! When a session starts with an auto placeholder title (`Session 7`, `Сессия 7`, empty), a
//! detached worker watches pi's session JSONL file until the first non-empty `user` message
//! appears, asks `pi --print` for a short title and falls back to a truncated first line of the
//! message when generation fails. Generated titles are stored only while the session still has an
//! auto placeholder, so a user or module supplied title is never overwritten.

use std::fs::File;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hive_core::domain::now_unix;
use hive_core::{Paths, SessionId};
use hive_ipc::event_names;
use serde_json::json;

use crate::{lock, Daemon};

/// System prompt for the one-shot title generator.
pub(crate) const TITLE_SYSTEM_PROMPT: &str = "Reply with only a short title for a coding \
session: 3 to 8 words, in the same language as the user's message, on a single line, with no \
quotes, no trailing punctuation and no explanations.";

/// Maximum number of user text characters included in the title prompt.
const MAX_PROMPT_CHARS: usize = 2000;
/// Maximum number of bytes read from the beginning of a pi session file.
const MAX_SESSION_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum generated title length in characters before appending `…`.
const MAX_GENERATED_TITLE_CHARS: usize = 64;
/// Maximum fallback title length in characters before appending `…`.
const MAX_FALLBACK_TITLE_CHARS: usize = 60;
/// Timeout for the one-shot `pi --print` title generator.
const GENERATOR_TIMEOUT: Duration = Duration::from_secs(30);
/// Poll interval of the session file watcher.
const POLL_INTERVAL: Duration = Duration::from_millis(350);
/// How often the wait loop checks whether the generator process has exited.
const WAIT_SLICE: Duration = Duration::from_millis(20);
/// Maximum number of bytes read from the generator's stdout.
const MAX_GENERATOR_STDOUT_BYTES: u64 = 64 * 1024;

/// Minimal daemon configuration needed to run the one-shot title generator without holding an
/// `Arc<Daemon>` across the blocking model call.
struct GeneratorConfig {
    pi_bin: PathBuf,
    default_model: String,
}

impl GeneratorConfig {
    fn from_daemon(daemon: &Daemon) -> Self {
        let pi_bin = daemon
            .options
            .pi_bin
            .clone()
            .unwrap_or_else(|| Paths::expand_tilde(&daemon.config.pi.binary));
        Self {
            pi_bin,
            default_model: daemon.config.general.default_model.trim().to_owned(),
        }
    }
}

/// Finds the pi session JSONL file for `session_id` under `<agent_dir>/sessions/*/`.
///
/// A file matches when its name is exactly `{id}.jsonl` or ends with `_{id}.jsonl`. When several
/// files match, the most recently modified one wins.
pub(crate) fn find_session_file(agent_dir: &Path, session_id: &SessionId) -> Option<PathBuf> {
    let sessions_dir = agent_dir.join("sessions");
    let entries = std::fs::read_dir(&sessions_dir).ok()?;
    let id = session_id.as_str();
    let exact = format!("{id}.jsonl");
    let suffix = format!("_{id}.jsonl");
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for file in files.flatten() {
            let Ok(file_type) = file.file_type() else {
                continue;
            };
            if !file_type.is_file() {
                continue;
            }
            let name = file.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name != exact && !name.ends_with(&suffix) {
                continue;
            }
            let Ok(metadata) = file.metadata() else {
                continue;
            };
            let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
            let replace = match &best {
                Some((best_modified, _)) => modified > *best_modified,
                None => true,
            };
            if replace {
                best = Some((modified, file.path()));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// Extracts the first non-empty text of a pi session's first `user` message.
///
/// Unparsable or partial lines are skipped. User content may be a plain JSON string or an array
/// of blocks: string elements and `{"type":"text","text":"..."}` blocks are joined with newlines,
/// other blocks (for example images) are ignored.
pub(crate) fn first_user_text(jsonl: &str) -> Option<String> {
    for line in jsonl.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value["type"] != "message" || value["message"]["role"] != "user" {
            continue;
        }
        let content = &value["message"]["content"];
        let text = match content {
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Array(blocks) => {
                let mut parts: Vec<&str> = Vec::new();
                for block in blocks {
                    match block {
                        serde_json::Value::String(text) => parts.push(text.as_str()),
                        serde_json::Value::Object(object)
                            if object.get("type").and_then(|value| value.as_str())
                                == Some("text") =>
                        {
                            if let Some(text) = object.get("text").and_then(|value| value.as_str())
                            {
                                parts.push(text);
                            }
                        }
                        _ => {}
                    }
                }
                parts.join("\n")
            }
            _ => continue,
        };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// Normalizes raw generator output into a short single-line session title.
pub(crate) fn sanitize_generated_title(raw: &str) -> Option<String> {
    let first = raw.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut title = first.to_owned();
    loop {
        let trimmed = title.trim();
        let Some(rest) = strip_title_prefix(trimmed) else {
            title = trimmed.to_owned();
            break;
        };
        title = rest.trim().to_owned();
        if title.is_empty() {
            return None;
        }
    }
    loop {
        let before = title.clone();
        title = trim_wrapping(&title)
            .trim_end_matches(['.', ':', ';', '!', '?'])
            .trim()
            .to_owned();
        if title == before {
            break;
        }
    }
    let collapsed = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    Some(truncate_with_ellipsis(
        &collapsed,
        MAX_GENERATED_TITLE_CHARS,
    ))
}

fn strip_title_prefix(line: &str) -> Option<&str> {
    let lower = line.to_lowercase();
    for prefix in ["title:", "заголовок:"] {
        if lower.starts_with(prefix) {
            return line.get(prefix.len()..);
        }
    }
    None
}

fn trim_wrapping(text: &str) -> &str {
    let mut text = text;
    loop {
        let before = text;
        text = text.trim();
        for ch in ['"', '\'', '«', '»', '`', '*'] {
            if let Some(rest) = text.strip_prefix(ch) {
                text = rest;
                break;
            }
        }
        for ch in ['"', '\'', '«', '»', '`', '*'] {
            if let Some(rest) = text.strip_suffix(ch) {
                text = rest;
                break;
            }
        }
        if text == before {
            return text;
        }
    }
}

fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        let Some(ch) = chars.next() else {
            return text.to_owned();
        };
        out.push(ch);
    }
    if chars.next().is_none() {
        return text.to_owned();
    }
    let trimmed = out.trim_end();
    let mut result = trimmed.to_owned();
    result.push('…');
    result
}

/// Heuristic fallback title from the first line of the user message.
pub(crate) fn fallback_title(user_text: &str) -> Option<String> {
    let first = user_text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let stripped = first
        .trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, '#' | '-' | '*' | '>'));
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    Some(truncate_with_ellipsis(&collapsed, MAX_FALLBACK_TITLE_CHARS))
}

/// Prompt sent to `pi --print` with the user's first message (truncated to 2000 characters).
pub(crate) fn title_prompt(user_text: &str) -> String {
    let truncated: String = user_text.chars().take(MAX_PROMPT_CHARS).collect();
    format!("Create a short session title from this first user message:\n\n{truncated}")
}

/// Runs the one-shot `pi --print` title generator and returns a sanitized title.
///
/// The watcher thread snapshots [`GeneratorConfig`] and drops its `Arc<Daemon>` before calling
/// this; `weak` is only used to detect daemon shutdown so the child process group can be killed.
fn run_generator_with(
    config: &GeneratorConfig,
    weak: &Weak<Daemon>,
    project_path: &Path,
    user_text: &str,
) -> Option<String> {
    let mut command = Command::new(&config.pi_bin);
    command
        .arg("--print")
        .arg("--no-session")
        .arg("--no-tools")
        .arg("--no-extensions")
        .arg("--no-skills")
        .arg("--no-mcp")
        .arg("--no-prompt-templates")
        .arg("--no-context-files")
        .arg("--thinking")
        .arg("off");
    if !config.default_model.is_empty() {
        command.arg("--model").arg(&config.default_model);
    }
    command
        .arg("--system-prompt")
        .arg(TITLE_SYSTEM_PROMPT)
        .arg("--")
        .arg(title_prompt(user_text));
    command
        .current_dir(project_path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn().ok()?;
    let Some(stdout) = child.stdout.take() else {
        kill_process_group(child.id());
        let _ = child.wait();
        return None;
    };
    let child_pid = child.id();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout
            .take(MAX_GENERATOR_STDOUT_BYTES)
            .read_to_end(&mut buffer);
        let _ = tx.send(buffer);
    });
    let deadline = Instant::now() + GENERATOR_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // The direct child is gone, but a descendant may still hold the stdout pipe
                // write end; kill the remaining group so the reader can finish.
                kill_process_group(child_pid);
                break status;
            }
            Ok(None) => {
                if weak.strong_count() == 0 || Instant::now() >= deadline {
                    kill_process_group(child_pid);
                    let _ = child.wait();
                    let _ = wait_for_reader(rx, reader, deadline);
                    return None;
                }
                std::thread::sleep(WAIT_SLICE);
            }
            Err(_) => {
                kill_process_group(child_pid);
                let _ = child.wait();
                let _ = wait_for_reader(rx, reader, deadline);
                return None;
            }
        }
    };
    let output = wait_for_reader(rx, reader, deadline).unwrap_or_default();
    if !status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output);
    sanitize_generated_title(&text)
}

/// Waits for the stdout reader thread within the remaining timeout budget.
///
/// On expiry returns `None` without joining, so a descendant holding the pipe cannot block the
/// caller forever; the thread ends once the pipe is closed.
fn wait_for_reader(
    rx: mpsc::Receiver<Vec<u8>>,
    reader: std::thread::JoinHandle<()>,
    deadline: Instant,
) -> Option<Vec<u8>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(remaining) {
        Ok(buffer) => {
            let _ = reader.join();
            Some(buffer)
        }
        Err(_) => None,
    }
}

fn kill_process_group(pid: u32) {
    // SAFETY: the child runs in its own process group (`process_group(0)`), so a negative pid
    // addresses only that group and cannot signal the daemon or unrelated processes. ESRCH (the
    // group already exited) is ignored like any other error.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// Writes a generated title only while the stored title is still an auto placeholder.
///
/// The check and the write happen under one store lock so a concurrent `sessions.rename` cannot
/// be overwritten between them.
pub(crate) fn set_generated_title(daemon: &Arc<Daemon>, id: &SessionId, title: String) {
    let store = lock(&daemon.store);
    let Ok(Some(mut summary)) = store.session(id) else {
        return;
    };
    if !hive_core::is_auto_session_title(summary.title.as_deref()) {
        return;
    }
    summary.title = Some(title);
    summary.updated_at = now_unix();
    if store.update_session(&summary).is_err() {
        return;
    }
    daemon.publish(event_names::SESSIONS_UPDATED, json!({"session": summary}));
    drop(store);
    daemon.status_dirty.store(true, Ordering::Release);
}

/// Starts the title watcher when `id` currently has an auto placeholder title.
///
/// A session already watched is not started twice: the dedupe check, store read and insert happen
/// atomically under the `title_tasks` lock (always locked before `store`). The worker holds only
/// a `Weak<Daemon>` and drops the upgraded reference before running the blocking generator.
pub(crate) fn spawn_if_auto_title(
    daemon: &Arc<Daemon>,
    id: &SessionId,
    project_path: &Path,
    explicit_session_file: Option<PathBuf>,
) {
    {
        let mut tasks = lock(&daemon.title_tasks);
        if tasks.contains(id) {
            return;
        }
        let is_auto = match lock(&daemon.store).session(id) {
            Ok(Some(summary)) => hive_core::is_auto_session_title(summary.title.as_deref()),
            _ => false,
        };
        if !is_auto {
            return;
        }
        tasks.insert(id.clone());
    }

    let weak = Arc::downgrade(daemon);
    let task_id = id.clone();
    let project_path = project_path.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("hive-title".into())
        .spawn(move || {
            run_title_task(weak, task_id, project_path, explicit_session_file);
        });
    if spawned.is_err() {
        lock(&daemon.title_tasks).remove(id);
    }
}

fn run_title_task(
    weak: Weak<Daemon>,
    id: SessionId,
    project_path: PathBuf,
    explicit_session_file: Option<PathBuf>,
) {
    let Some(user_text) = wait_for_first_user_text(&weak, &id, explicit_session_file.as_deref())
    else {
        return;
    };
    let Some(daemon) = weak.upgrade() else {
        return;
    };
    let config = GeneratorConfig::from_daemon(&daemon);
    drop(daemon);
    let title = run_generator_with(&config, &weak, &project_path, &user_text)
        .or_else(|| fallback_title(&user_text));
    let Some(daemon) = weak.upgrade() else {
        return;
    };
    let mut tasks = lock(&daemon.title_tasks);
    if let Some(title) = title {
        set_generated_title(&daemon, &id, title);
    }
    tasks.remove(&id);
}

fn wait_for_first_user_text(
    weak: &Weak<Daemon>,
    id: &SessionId,
    explicit_session_file: Option<&Path>,
) -> Option<String> {
    let mut last_seen: Option<(u64, SystemTime)> = None;
    let mut resolved: Option<PathBuf> = None;
    loop {
        let daemon = weak.upgrade()?;
        // Read the session into a local first so no store guard is alive when `title_tasks` is
        // locked below (lock order is always `title_tasks` before `store`).
        let stored = {
            let store = lock(&daemon.store);
            store.session(id)
        };
        let summary = match stored {
            Ok(Some(summary)) => summary,
            Ok(None) | Err(_) => {
                lock(&daemon.title_tasks).remove(id);
                return None;
            }
        };
        if !hive_core::is_auto_session_title(summary.title.as_deref()) {
            lock(&daemon.title_tasks).remove(id);
            return None;
        }
        let file = match &resolved {
            Some(path) if path.is_file() => Some(path.clone()),
            _ => {
                let explicit = explicit_session_file.or(summary.pi_session_file.as_deref());
                let found = explicit
                    .filter(|path| path.is_file())
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        find_session_file(&Paths::expand_tilde(&daemon.config.pi.agent_dir), id)
                    });
                resolved = found.clone();
                found
            }
        };
        if let Some(file) = file {
            if let Ok(metadata) = std::fs::metadata(&file) {
                let stamp = (metadata.len(), metadata.modified().unwrap_or(UNIX_EPOCH));
                if last_seen != Some(stamp) {
                    last_seen = Some(stamp);
                    if let Some(text) = read_first_user_text(&file) {
                        return Some(text);
                    }
                }
            }
        }
        if summary.state.is_terminal() {
            // Atomic dedupe handoff: only release the id when the store (read while still holding
            // `title_tasks`) confirms the session is gone, renamed or still terminal. If a resume
            // just started a new run, keep watching it instead of dropping the id.
            let mut tasks = lock(&daemon.title_tasks);
            let still_watch = match lock(&daemon.store).session(id) {
                Ok(Some(current)) => {
                    hive_core::is_auto_session_title(current.title.as_deref())
                        && !current.state.is_terminal()
                }
                _ => false,
            };
            if still_watch {
                drop(tasks);
                drop(daemon);
                resolved = None;
                last_seen = None;
                continue;
            }
            tasks.remove(id);
            return None;
        }
        drop(daemon);
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn read_first_user_text(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_SESSION_BYTES).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    first_user_text(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn find_session_file_matches_exact_and_suffix_and_prefers_newest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let agent_dir = dir.path();
        let old_dir = agent_dir.join("sessions").join("old");
        let new_dir = agent_dir.join("sessions").join("new");
        std::fs::create_dir_all(&old_dir).expect("old dir");
        std::fs::create_dir_all(&new_dir).expect("new dir");

        let old = old_dir.join("2026-12-29T00-00-00-000Z_s1.jsonl");
        let exact = new_dir.join("s2.jsonl");
        let unrelated = new_dir.join("other.jsonl");
        std::fs::write(&old, "{}\n").expect("write old");
        std::fs::write(&exact, "{}\n").expect("write exact");
        std::fs::write(&unrelated, "{}\n").expect("write unrelated");

        let id = SessionId::new("s1");
        assert_eq!(find_session_file(agent_dir, &id), Some(old));

        let exact_id = SessionId::new("s2");
        assert_eq!(find_session_file(agent_dir, &exact_id), Some(exact));

        let missing = SessionId::new("missing");
        assert_eq!(find_session_file(agent_dir, &missing), None);
        assert_eq!(find_session_file(&agent_dir.join("nope"), &id), None);
    }

    #[test]
    fn find_session_file_prefers_most_recently_modified_match() {
        let dir = tempfile::tempdir().expect("tempdir");
        let agent_dir = dir.path();
        let a = agent_dir.join("sessions").join("a");
        let b = agent_dir.join("sessions").join("b");
        std::fs::create_dir_all(&a).expect("a dir");
        std::fs::create_dir_all(&b).expect("b dir");
        let first = a.join("first_s3.jsonl");
        let second = b.join("second_s3.jsonl");
        std::fs::write(&first, "{}\n").expect("write first");
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&second, "{}\n").expect("write second");

        let id = SessionId::new("s3");
        assert_eq!(find_session_file(agent_dir, &id), Some(second));

        // Touch the first file so it becomes the most recently modified match.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&first, "{}\n").expect("rewrite first");
        assert_eq!(find_session_file(agent_dir, &id), Some(first));
    }

    #[test]
    fn first_user_text_skips_bad_and_empty_lines_and_joins_blocks() {
        let lines = [
            json!({"type": "session", "version": 3}),
            json!({"type": "message", "message": {"role": "user", "content": "   "}}),
            json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
            json!({"type": "message", "message": {"role": "user", "content": [
                {"type": "text", "text": "First part"},
                {"type": "image", "data": "abc"},
                "Second part",
                {"type": "text", "text": "Third part"}
            ]}}),
            json!({"type": "message", "message": {"role": "user", "content": "Later"}}),
        ];
        let mut text = String::from("not json\n");
        for line in lines {
            text.push_str(&serde_json::to_string(&line).expect("json"));
            text.push('\n');
        }
        assert_eq!(
            first_user_text(&text),
            Some("First part\nSecond part\nThird part".to_owned())
        );
        assert_eq!(first_user_text("not json\n{}\n"), None);
    }

    #[test]
    fn first_user_text_handles_string_content_and_partial_last_line() {
        let line = json!({"type": "message", "message": {"role": "user", "content": "  Hello  "}});
        let mut text = serde_json::to_string(&line).expect("json");
        text.push_str("\n{\"type\":\"message\",\"message\":{\"role\":\"user\"");
        assert_eq!(first_user_text(&text), Some("Hello".to_owned()));
    }

    #[test]
    fn sanitize_generated_title_strips_prefix_quotes_and_punctuation() {
        assert_eq!(
            sanitize_generated_title("  Title: \"  Fix login bug.  \"  \nsecond line"),
            Some("Fix login bug".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("ЗАГОЛОВОК: «Починить вход в систему»;"),
            Some("Починить вход в систему".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("`**Add   auth**`"),
            Some("Add auth".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("Fix login bug!?"),
            Some("Fix login bug".to_owned())
        );
        assert_eq!(sanitize_generated_title("   \n\t"), None);
        assert_eq!(sanitize_generated_title("Title:"), None);
        assert_eq!(sanitize_generated_title("\"  .  \""), None);
    }

    #[test]
    fn sanitize_generated_title_caps_at_64_chars_with_ellipsis() {
        let long = "a".repeat(100);
        let title = sanitize_generated_title(&long).expect("title");
        assert_eq!(title.chars().count(), 65);
        assert_eq!(title.chars().take(64).collect::<String>(), "a".repeat(64));
        assert!(title.ends_with('…'));

        let multibyte = "я".repeat(70);
        let title = sanitize_generated_title(&multibyte).expect("title");
        assert_eq!(title.chars().count(), 65);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn fallback_title_uses_first_line_strips_markers_and_caps_at_60() {
        assert_eq!(
            fallback_title("\n## - * Please   fix login \nsecond line"),
            Some("Please fix login".to_owned())
        );
        assert_eq!(fallback_title("   \n  \n"), None);

        let long = "б".repeat(75);
        let title = fallback_title(&long).expect("title");
        assert_eq!(title.chars().count(), 61);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn title_prompt_truncates_user_text_on_char_boundary() {
        let long = format!("{}я", "a".repeat(2000));
        let prompt = title_prompt(&long);
        assert!(prompt.contains(&"a".repeat(2000)));
        assert!(!prompt.contains("я"));

        let multibyte = "я".repeat(2001);
        let prompt = title_prompt(&multibyte);
        assert!(prompt.contains(&"я".repeat(2000)));
        assert!(!prompt.contains(&"я".repeat(2001)));
    }
}
