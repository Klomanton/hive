//! Daemon-side provider auth checks for `subs.status` (spec §10, T14).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::subs::{parse_auth_check, AuthCheck, ProviderStatus, Readiness};

/// Budget for one `pi auth check --provider <p> --json` call.
const AUTH_CHECK_TIMEOUT: Duration = Duration::from_secs(3);
/// How often the child process exit status is polled.
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Runs `<pi_bin> auth check --provider <provider> --json` with a timeout.
///
/// Spawn failures, timeouts and non-zero exits without JSON on stdout map to `Unknown` with a
/// readable reason; malformed JSON on a successful exit is reported by `parse_auth_check`.
pub struct PiAuthCheck {
    binary: PathBuf,
    timeout: Duration,
}

impl PiAuthCheck {
    pub fn new(binary: PathBuf) -> Self {
        Self {
            binary,
            timeout: AUTH_CHECK_TIMEOUT,
        }
    }
}

impl AuthCheck for PiAuthCheck {
    fn check(&self, provider: &str) -> ProviderStatus {
        let output = Command::new(&self.binary)
            .args(["auth", "check", "--provider", provider, "--json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match output {
            Ok(child) => child,
            Err(err) => {
                return unknown(
                    provider,
                    Some(format!("cannot run {}: {err}", self.binary.display())),
                );
            }
        };
        let stdout_reader = spawn_reader(child.stdout.take());
        let stderr_reader = spawn_reader(child.stderr.take());
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return unknown(provider, Some(format!("cannot wait for auth check: {err}")));
                }
            }
        };
        let stdout = join_reader(stdout_reader);
        let stderr = join_reader(stderr_reader);
        let Some(status) = status else {
            return unknown(
                provider,
                Some(format!(
                    "auth check timed out after {}s",
                    self.timeout.as_secs()
                )),
            );
        };
        if !status.success() && stdout.trim().is_empty() {
            let stderr = stderr.trim();
            let reason = if stderr.is_empty() {
                format!("auth check failed with {status}")
            } else {
                format!("auth check failed with {status}: {stderr}")
            };
            return unknown(provider, Some(reason));
        }
        let mut parsed = parse_auth_check(&stdout);
        if parsed.provider.is_empty() {
            parsed.provider = provider.to_owned();
        }
        parsed
    }
}

fn unknown(provider: &str, reason: Option<String>) -> ProviderStatus {
    ProviderStatus {
        provider: provider.to_owned(),
        readiness: Readiness::Unknown,
        reason,
    }
}

fn spawn_reader<R: Read + Send + 'static>(pipe: Option<R>) -> Option<JoinHandle<String>> {
    let mut pipe = pipe?;
    Some(std::thread::spawn(move || {
        let mut text = String::new();
        let _ = pipe.read_to_string(&mut text);
        text
    }))
}

fn join_reader(handle: Option<JoinHandle<String>>) -> String {
    handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default()
}
