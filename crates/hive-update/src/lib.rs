//! Update checking, download verification and installation for hive releases.
//!
//! The crate talks to the GitHub releases API (or a compatible mock), verifies the
//! downloaded tarball against `SHA256SUMS`, unpacks it safely and installs files into
//! a prefix using a two-phase write/rename.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

pub mod daemon;

/// Maximum total size of the extracted release archive (200 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024;

const MAX_RELEASE_JSON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: u64 = 100_000;
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const HTTP_ARCHIVE_TIMEOUT: Duration = Duration::from_secs(300);
const REQUIRED_BINS: [&str; 3] = ["hive", "hived", "hive-cli"];
const SOURCE_UNIT: &str = "lib/systemd/user/hived.service";
const SOURCE_DESKTOP: &str = "share/applications/hive.desktop";
const SOURCE_ICON: &str = "share/icons/hicolor/scalable/apps/hive.svg";
const DEST_DESKTOP: &str = "share/applications/hive.desktop";
const DEST_ICON: &str = "share/icons/hicolor/scalable/apps/hive.svg";
const DEST_UNIT_SYSTEM: &str = "lib/systemd/user/hived.service";
const DEST_UNIT_USER: &str = "share/systemd/user/hived.service";

fn user_agent() -> String {
    format!("hive-updater/{}", env!("CARGO_PKG_VERSION"))
}

/// Result of checking the latest published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    /// Version currently installed on this machine.
    pub current: String,
    /// Latest published release version (without leading `v`).
    pub latest: String,
    /// Whether `latest` is newer than `current` according to semver.
    pub update_available: bool,
    /// Name of the Linux x86_64 tarball asset for `latest`.
    pub asset_name: Option<String>,
    /// Download URL of the tarball asset.
    pub asset_url: Option<String>,
    /// Download URL of the `SHA256SUMS` asset.
    pub checksum_url: Option<String>,
}

/// Downloaded and verified release tarball.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub result: CheckResult,
    pub tarball: Vec<u8>,
    pub sha256: String,
}

impl Downloaded {
    /// Extracts the verified tarball into `destination` and returns the path to `hive-<latest>/`.
    pub fn extract_to(&self, destination: &Path) -> Result<PathBuf, UpdateError> {
        extract_tarball(&self.tarball, &self.result.latest, destination)
    }
}

/// Installation layout controlling where the systemd user unit is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallLayout {
    /// System-wide prefix (for example `/usr`): unit goes to `<prefix>/lib/systemd/user/`.
    System,
    /// Per-user prefix (for example `~/.local`): unit goes to `<prefix>/share/systemd/user/`.
    User,
}

/// Verified release extracted into a temporary directory, ready to be installed.
#[derive(Debug)]
pub struct StagedRelease {
    _temp: TempDir,
    root: PathBuf,
}

impl StagedRelease {
    /// Path to the extracted `hive-<latest>/` directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Installs the staged files into `prefix` using the system layout ([`install`]).
    pub fn install(&self, prefix: &Path) -> Result<InstalledFiles, UpdateError> {
        install(&self.root, prefix)
    }

    /// Installs the staged files into `prefix` using an explicit [`InstallLayout`].
    pub fn install_with_layout(
        &self,
        prefix: &Path,
        layout: InstallLayout,
    ) -> Result<InstalledFiles, UpdateError> {
        install_with_layout(&self.root, prefix, layout)
    }
}

/// Files written by [`install`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFiles {
    pub files: Vec<PathBuf>,
}

/// Errors returned by update checks, downloads and installation.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("invalid version `{value}`: {reason}")]
    InvalidVersion { value: String, reason: String },
    #[error("HTTP request to {url} failed: {message}")]
    Http { url: String, message: String },
    #[error("HTTP {status} for {url}")]
    HttpStatus { url: String, status: u16 },
    #[error("invalid response from {url}: {message}")]
    Response { url: String, message: String },
    #[error("release {version} has no `{asset}` asset")]
    MissingAsset { version: String, asset: String },
    #[error("asset URL `{url}` is not allowed: {reason}")]
    UnsafeUrl { url: String, reason: String },
    #[error("SHA256SUMS has no checksum for `{asset}`")]
    MissingChecksum { asset: String },
    #[error("invalid checksum line for `{asset}` in SHA256SUMS")]
    InvalidChecksum { asset: String },
    #[error("checksum mismatch for `{asset}`: expected {expected}, got {actual}")]
    ChecksumMismatch {
        asset: String,
        expected: String,
        actual: String,
    },
    #[error("cannot read archive: {message}")]
    Archive { message: String },
    #[error("unsafe archive entry `{entry}`: {reason}")]
    UnsafeEntry { entry: String, reason: String },
    #[error("archive is too large (limit {limit} bytes)")]
    TooLarge { limit: u64 },
    #[error("archive is missing required file `{path}`")]
    MissingFile { path: String },
    #[error("permission denied writing {} (choose a writable prefix such as ~/.local)", .dir.display())]
    PermissionDenied {
        dir: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("I/O error at {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

#[derive(Debug, Deserialize)]
struct ReleasePayload {
    tag_name: String,
    #[serde(default)]
    assets: Vec<AssetPayload>,
}

#[derive(Debug, Deserialize)]
struct AssetPayload {
    name: String,
    browser_download_url: String,
}

/// Fetches the latest GitHub release and compares it with `current`.
pub fn check_latest(current: &str, api_base: &str) -> Result<CheckResult, UpdateError> {
    let current_version = parse_version(current)?;
    let url = format!(
        "{}/repos/Klomanton/hive/releases/latest",
        api_base.trim_end_matches('/')
    );
    let body = http_get(
        &url,
        Some("application/vnd.github+json"),
        MAX_RELEASE_JSON_BYTES,
        false,
    )?;
    let payload: ReleasePayload =
        serde_json::from_slice(&body).map_err(|err| UpdateError::Response {
            url: url.clone(),
            message: format!("cannot parse release JSON: {err}"),
        })?;
    let tag = payload.tag_name.trim();
    let version_text = tag.strip_prefix('v').unwrap_or(tag);
    let latest_version =
        Version::parse(version_text).map_err(|err| UpdateError::InvalidVersion {
            value: tag.to_owned(),
            reason: err.to_string(),
        })?;

    let tarball_name = format!("hive-{latest_version}-linux-x86_64.tar.gz");
    let tarball = payload
        .assets
        .iter()
        .find(|asset| asset.name == tarball_name)
        .ok_or_else(|| UpdateError::MissingAsset {
            version: latest_version.to_string(),
            asset: tarball_name.clone(),
        })?;
    let sums = payload
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS")
        .ok_or_else(|| UpdateError::MissingAsset {
            version: latest_version.to_string(),
            asset: "SHA256SUMS".to_owned(),
        })?;
    let update_available = latest_version > current_version;
    if !update_available {
        return Ok(CheckResult {
            current: current.to_owned(),
            latest: latest_version.to_string(),
            update_available: false,
            asset_name: None,
            asset_url: None,
            checksum_url: None,
        });
    }
    validate_asset_url(api_base, &tarball.browser_download_url)?;
    validate_asset_url(api_base, &sums.browser_download_url)?;

    Ok(CheckResult {
        current: current.to_owned(),
        latest: latest_version.to_string(),
        update_available,
        asset_name: Some(tarball_name),
        asset_url: Some(tarball.browser_download_url.clone()),
        checksum_url: Some(sums.browser_download_url.clone()),
    })
}

/// Downloads the release tarball and verifies it against `SHA256SUMS`.
pub fn download_and_verify(
    api_base: &str,
    result: &CheckResult,
) -> Result<Downloaded, UpdateError> {
    let latest = &result.latest;
    let asset_name = result
        .asset_name
        .clone()
        .ok_or_else(|| UpdateError::MissingAsset {
            version: latest.clone(),
            asset: format!("hive-{latest}-linux-x86_64.tar.gz"),
        })?;
    let asset_url = result
        .asset_url
        .clone()
        .ok_or_else(|| UpdateError::MissingAsset {
            version: latest.clone(),
            asset: asset_name.clone(),
        })?;
    let checksum_url = result
        .checksum_url
        .clone()
        .ok_or_else(|| UpdateError::MissingAsset {
            version: latest.clone(),
            asset: "SHA256SUMS".to_owned(),
        })?;
    validate_asset_url(api_base, &asset_url)?;
    validate_asset_url(api_base, &checksum_url)?;

    let sums_body = http_get(&checksum_url, None, MAX_SUMS_BYTES, false)?;
    let expected = checksum_for(&sums_body, &asset_name)?;
    let tarball = http_get(&asset_url, None, MAX_ARCHIVE_BYTES, true)?;
    let actual = sha256_hex(&tarball);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(UpdateError::ChecksumMismatch {
            asset: asset_name,
            expected,
            actual,
        });
    }
    Ok(Downloaded {
        result: result.clone(),
        tarball,
        sha256: actual,
    })
}

/// Downloads, verifies and extracts the release into a temporary directory.
pub fn stage_release(api_base: &str, result: &CheckResult) -> Result<StagedRelease, UpdateError> {
    let downloaded = download_and_verify(api_base, result)?;
    let temp = TempDir::new().map_err(|err| UpdateError::Io {
        path: std::env::temp_dir(),
        source: err,
    })?;
    let root = downloaded.extract_to(temp.path())?;
    Ok(StagedRelease { _temp: temp, root })
}

/// Downloads, verifies, extracts and installs the release into `prefix`.
pub fn install_release(
    api_base: &str,
    result: &CheckResult,
    prefix: &Path,
) -> Result<InstalledFiles, UpdateError> {
    let staged = stage_release(api_base, result)?;
    staged.install(prefix)
}

/// Extracts a gzipped tarball into `destination`, requiring the single top-level
/// directory `hive-<version>/` and rejecting unsafe entries.
pub fn extract_tarball(
    tarball: &[u8],
    version: &str,
    destination: &Path,
) -> Result<PathBuf, UpdateError> {
    let top_name = format!("hive-{version}");
    fs::create_dir_all(destination).map_err(|err| UpdateError::Io {
        path: destination.to_path_buf(),
        source: err,
    })?;
    let top_dir = destination.join(&top_name);
    let decoder = GzDecoder::new(Cursor::new(tarball));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(archive_error)?;
    let mut entries_seen: u64 = 0;
    let mut total_written: u64 = 0;
    for entry in entries {
        let mut entry = entry.map_err(archive_error)?;
        entries_seen = entries_seen.saturating_add(1);
        if entries_seen > MAX_ARCHIVE_ENTRIES {
            return Err(UpdateError::Archive {
                message: format!("too many archive entries (limit {MAX_ARCHIVE_ENTRIES})"),
            });
        }
        let entry_type = entry.header().entry_type();
        let is_dir = entry_type.is_dir();
        let is_file = entry_type.is_file();
        if !is_dir && !is_file {
            let entry_name = entry_display_path(&entry);
            return Err(UpdateError::UnsafeEntry {
                entry: entry_name,
                reason: format!("unsupported entry type `{entry_type:?}`"),
            });
        }
        let path = entry.path().map_err(archive_error)?.into_owned();
        let entry_name = path.display().to_string();
        let relative = relative_inside_top(&path, &top_name, &entry_name)?;
        if relative.as_os_str().is_empty() {
            if !is_dir {
                return Err(UpdateError::UnsafeEntry {
                    entry: entry_name,
                    reason: format!("top-level entry `{top_name}` must be a directory"),
                });
            }
            fs::create_dir_all(&top_dir).map_err(|err| UpdateError::Io {
                path: top_dir.clone(),
                source: err,
            })?;
            continue;
        }
        let target = top_dir.join(&relative);
        if is_dir {
            fs::create_dir_all(&target).map_err(|err| UpdateError::Io {
                path: target.clone(),
                source: err,
            })?;
            continue;
        }
        let declared_size = entry.header().size().map_err(archive_error)?;
        if total_written.saturating_add(declared_size) > MAX_ARCHIVE_BYTES {
            return Err(UpdateError::TooLarge {
                limit: MAX_ARCHIVE_BYTES,
            });
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| UpdateError::Io {
                path: parent.to_path_buf(),
                source: err,
            })?;
        }
        let mut output = File::create(&target).map_err(|err| UpdateError::Io {
            path: target.clone(),
            source: err,
        })?;
        let remaining = MAX_ARCHIVE_BYTES - total_written;
        let mut limited = (&mut entry).take(remaining.saturating_add(1));
        let copied = io::copy(&mut limited, &mut output).map_err(|err| UpdateError::Io {
            path: target.clone(),
            source: err,
        })?;
        if copied > remaining {
            let _ = fs::remove_file(&target);
            return Err(UpdateError::TooLarge {
                limit: MAX_ARCHIVE_BYTES,
            });
        }
        total_written = total_written.saturating_add(copied);
        if let Ok(mode) = entry.header().mode() {
            let mode = mode & 0o777;
            if mode != 0 {
                fs::set_permissions(&target, fs::Permissions::from_mode(mode)).map_err(|err| {
                    UpdateError::Io {
                        path: target.clone(),
                        source: err,
                    }
                })?;
            }
        }
    }

    for name in REQUIRED_BINS {
        let path = top_dir.join("bin").join(name);
        let metadata = fs::symlink_metadata(&path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                UpdateError::MissingFile {
                    path: format!("bin/{name}"),
                }
            } else {
                UpdateError::Io { path, source: err }
            }
        })?;
        if !metadata.file_type().is_file() {
            return Err(UpdateError::MissingFile {
                path: format!("bin/{name}"),
            });
        }
    }
    Ok(top_dir)
}

/// Returns the per-user installation prefix `$HOME/.local`, or `None` when `HOME`
/// is unset or empty.
pub fn user_prefix() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if home.is_empty() {
        return None;
    }
    Some(PathBuf::from(home).join(".local"))
}

/// Returns the [`InstallLayout`] matching `prefix` for an explicit `home` directory:
/// [`InstallLayout::User`] when `prefix` equals `<home>/.local` (ignoring a trailing
/// slash), otherwise [`InstallLayout::System`].
pub fn layout_for_prefix_with_home(prefix: &Path, home: &Path) -> InstallLayout {
    if is_user_prefix(prefix, &home.join(".local")) {
        InstallLayout::User
    } else {
        InstallLayout::System
    }
}

/// Returns [`InstallLayout::User`] when `prefix` equals [`user_prefix`] (ignoring a
/// trailing slash), otherwise [`InstallLayout::System`].
pub fn layout_for_prefix(prefix: &Path) -> InstallLayout {
    match user_prefix() {
        Some(user_prefix) if is_user_prefix(prefix, &user_prefix) => InstallLayout::User,
        _ => InstallLayout::System,
    }
}

fn is_user_prefix(prefix: &Path, user_prefix: &Path) -> bool {
    let mut left = prefix.components();
    let mut right = user_prefix.components();
    loop {
        match (left.next(), right.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// Installs extracted release files from `extracted_dir` (`hive-<latest>/`) into `prefix`
/// using the system layout ([`InstallLayout::System`]).
///
/// All files are first written to temporary siblings and only then renamed over the
/// targets, so a write failure leaves existing files untouched.
pub fn install(extracted_dir: &Path, prefix: &Path) -> Result<InstalledFiles, UpdateError> {
    install_with_layout(extracted_dir, prefix, InstallLayout::System)
}

/// Installs extracted release files from `extracted_dir` (`hive-<latest>/`) into `prefix`
/// using an explicit [`InstallLayout`].
///
/// Binaries always go to `<prefix>/bin/`, the desktop file and icon always go to
/// `<prefix>/share/...`; the systemd user unit goes to `<prefix>/lib/systemd/user/` for
/// [`InstallLayout::System`] and `<prefix>/share/systemd/user/` for [`InstallLayout::User`].
/// The `ExecStart=` and `Exec=` lines of the installed unit and desktop file are rewritten
/// to absolute paths inside `prefix`.
///
/// All files are first written to temporary siblings and only then renamed over the
/// targets, so a write failure leaves existing files untouched.
pub fn install_with_layout(
    extracted_dir: &Path,
    prefix: &Path,
    layout: InstallLayout,
) -> Result<InstalledFiles, UpdateError> {
    let mut plan: Vec<PlannedFile> = Vec::new();
    let bin_dir = extracted_dir.join("bin");
    let metadata = fs::symlink_metadata(&bin_dir).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            UpdateError::MissingFile {
                path: "bin".to_owned(),
            }
        } else {
            UpdateError::Io {
                path: bin_dir.clone(),
                source: err,
            }
        }
    })?;
    if !metadata.file_type().is_dir() {
        return Err(UpdateError::MissingFile {
            path: "bin".to_owned(),
        });
    }
    let mut bin_names: Vec<String> = Vec::new();
    let entries = fs::read_dir(&bin_dir).map_err(|err| UpdateError::Io {
        path: bin_dir.clone(),
        source: err,
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| UpdateError::Io {
            path: bin_dir.clone(),
            source: err,
        })?;
        let file_type = entry.file_type().map_err(|err| UpdateError::Io {
            path: entry.path(),
            source: err,
        })?;
        if !file_type.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        bin_names.push(name);
    }
    bin_names.sort();
    for required in REQUIRED_BINS {
        if !bin_names.iter().any(|name| name == required) {
            return Err(UpdateError::MissingFile {
                path: format!("bin/{required}"),
            });
        }
    }
    for name in &bin_names {
        plan.push(PlannedFile {
            source: bin_dir.join(name),
            target: prefix.join("bin").join(name),
            mode: 0o755,
            content: None,
        });
    }

    let unit_destination = match layout {
        InstallLayout::System => DEST_UNIT_SYSTEM,
        InstallLayout::User => DEST_UNIT_USER,
    };
    let optional = [
        (SOURCE_UNIT, unit_destination, Some("ExecStart=")),
        (SOURCE_DESKTOP, DEST_DESKTOP, Some("Exec=")),
        (SOURCE_ICON, DEST_ICON, None),
    ];
    for (relative, destination, directive) in optional {
        let source = extracted_dir.join(relative);
        match fs::symlink_metadata(&source) {
            Ok(metadata) if metadata.file_type().is_file() => {
                let content =
                    match directive {
                        Some(directive) => {
                            let bytes = fs::read(&source).map_err(|err| UpdateError::Io {
                                path: source.clone(),
                                source: err,
                            })?;
                            let text =
                                String::from_utf8(bytes).map_err(|err| UpdateError::Archive {
                                    message: format!(
                                        "optional file `{relative}` is not valid UTF-8: {err}"
                                    ),
                                })?;
                            let binary = if directive == "ExecStart=" {
                                prefix.join("bin").join("hived")
                            } else {
                                prefix.join("bin").join("hive")
                            };
                            let rewritten = rewrite_exec_line(&text, directive, &binary)
                                .ok_or_else(|| UpdateError::Archive {
                                    message: format!(
                                        "optional file `{relative}` has no `{directive}` line"
                                    ),
                                })?;
                            Some(rewritten.into_bytes())
                        }
                        None => None,
                    };
                plan.push(PlannedFile {
                    source,
                    target: prefix.join(destination),
                    mode: 0o644,
                    content,
                });
            }
            Ok(_) => {
                return Err(UpdateError::Archive {
                    message: format!("optional path `{relative}` is not a regular file"),
                });
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(UpdateError::Io {
                    path: source,
                    source: err,
                });
            }
        }
    }

    let pid = std::process::id();
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for planned in &plan {
        match stage_file(
            &planned.source,
            &planned.target,
            planned.mode,
            pid,
            planned.content.as_deref(),
        ) {
            Ok(temp) => staged.push((temp, planned.target.clone())),
            Err(err) => {
                cleanup_temps(&staged);
                return Err(err);
            }
        }
    }
    let mut installed = Vec::with_capacity(staged.len());
    for (index, (temp, target)) in staged.iter().enumerate() {
        if let Err(err) = fs::rename(temp, target) {
            for (remaining_temp, _) in &staged[index..] {
                let _ = fs::remove_file(remaining_temp);
            }
            let dir = target.parent().unwrap_or(prefix);
            return Err(map_write_error(dir, err));
        }
        installed.push(target.clone());
    }
    Ok(InstalledFiles { files: installed })
}

struct PlannedFile {
    source: PathBuf,
    target: PathBuf,
    mode: u32,
    content: Option<Vec<u8>>,
}

/// Rewrites the line starting with `directive` to point at `binary`, quoting the path
/// when it contains whitespace. All other lines are kept unchanged.
fn rewrite_exec_line(content: &str, directive: &str, binary: &Path) -> Option<String> {
    let path_text = binary.to_string_lossy();
    let quoted = if path_text.chars().any(char::is_whitespace) {
        format!("\"{path_text}\"")
    } else {
        path_text.into_owned()
    };
    let replacement = format!("{directive}{quoted}");
    let mut output = String::with_capacity(content.len() + replacement.len());
    let mut replaced = false;
    for line in content.split_inclusive('\n') {
        let (without_newline, ending) = match line.strip_suffix('\n') {
            Some(rest) if rest.ends_with('\r') => (&rest[..rest.len() - 1], "\r\n"),
            Some(rest) => (rest, "\n"),
            None => (line, ""),
        };
        if without_newline.starts_with(directive) {
            output.push_str(&replacement);
            output.push_str(ending);
            replaced = true;
        } else {
            output.push_str(line);
        }
    }
    replaced.then_some(output)
}

fn stage_file(
    source: &Path,
    target: &Path,
    mode: u32,
    pid: u32,
    content: Option<&[u8]>,
) -> Result<PathBuf, UpdateError> {
    let Some(parent) = target.parent() else {
        return Err(UpdateError::Io {
            path: target.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "target has no parent directory",
            ),
        });
    };
    fs::create_dir_all(parent).map_err(|err| map_write_error(parent, err))?;
    let temp = temp_path(target, pid);
    let result = (|| -> Result<(), UpdateError> {
        let bytes = match content {
            Some(content) => content.to_vec(),
            None => fs::read(source).map_err(|err| UpdateError::Io {
                path: source.to_path_buf(),
                source: err,
            })?,
        };
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)
            .map_err(|err| map_write_error(parent, err))?;
        file.write_all(&bytes)
            .map_err(|err| map_write_error(parent, err))?;
        file.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|err| map_write_error(parent, err))?;
        file.sync_all()
            .map_err(|err| map_write_error(parent, err))?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(temp),
        Err(err) => {
            let _ = fs::remove_file(&temp);
            Err(err)
        }
    }
}

fn temp_path(target: &Path, pid: u32) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(format!(".tmp.{pid}"));
    PathBuf::from(name)
}

fn cleanup_temps(staged: &[(PathBuf, PathBuf)]) {
    for (temp, _) in staged {
        let _ = fs::remove_file(temp);
    }
}

fn relative_inside_top(
    path: &Path,
    top_name: &str,
    entry_name: &str,
) -> Result<PathBuf, UpdateError> {
    let mut components = path.components();
    match components.next() {
        Some(Component::Normal(first)) if first == OsStr::new(top_name) => {}
        _ => {
            return Err(UpdateError::UnsafeEntry {
                entry: entry_name.to_owned(),
                reason: format!("entry must be inside `{top_name}/`"),
            });
        }
    }
    let mut relative = PathBuf::new();
    for component in components {
        match component {
            Component::Normal(part) => relative.push(part),
            _ => {
                return Err(UpdateError::UnsafeEntry {
                    entry: entry_name.to_owned(),
                    reason: "path contains an unsafe component".to_owned(),
                });
            }
        }
    }
    Ok(relative)
}

fn entry_display_path<R: Read>(entry: &tar::Entry<'_, R>) -> String {
    match entry.path() {
        Ok(path) => path.display().to_string(),
        Err(_) => "<unreadable path>".to_owned(),
    }
}

fn archive_error(err: io::Error) -> UpdateError {
    UpdateError::Archive {
        message: err.to_string(),
    }
}

fn map_write_error(dir: &Path, err: io::Error) -> UpdateError {
    if err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(30) {
        UpdateError::PermissionDenied {
            dir: dir.to_path_buf(),
            source: err,
        }
    } else {
        UpdateError::Io {
            path: dir.to_path_buf(),
            source: err,
        }
    }
}

fn parse_version(value: &str) -> Result<Version, UpdateError> {
    let text = value.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    Version::parse(text).map_err(|err| UpdateError::InvalidVersion {
        value: value.to_owned(),
        reason: err.to_string(),
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn checksum_for(sums: &[u8], asset_name: &str) -> Result<String, UpdateError> {
    let text = String::from_utf8_lossy(sums);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let name = name.strip_prefix('*').unwrap_or(name);
        if name != asset_name {
            continue;
        }
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(UpdateError::InvalidChecksum {
                asset: asset_name.to_owned(),
            });
        }
        return Ok(hash.to_ascii_lowercase());
    }
    Err(UpdateError::MissingChecksum {
        asset: asset_name.to_owned(),
    })
}

fn local_http_authority(url: &str) -> Option<(String, Option<u16>)> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port.parse::<u16>().ok()?)),
        None => (authority, None),
    };
    let host = host.to_ascii_lowercase();
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    Some((host, port))
}

fn validate_asset_url(api_base: &str, url: &str) -> Result<(), UpdateError> {
    if let Some(rest) = url.strip_prefix("https://") {
        if !rest.is_empty() && !rest.starts_with('/') {
            return Ok(());
        }
        return Err(UpdateError::UnsafeUrl {
            url: url.to_owned(),
            reason: "missing host".to_owned(),
        });
    }
    if let Some(base_authority) = local_http_authority(api_base) {
        if let Some(asset_authority) = local_http_authority(url) {
            if asset_authority == base_authority {
                return Ok(());
            }
            return Err(UpdateError::UnsafeUrl {
                url: url.to_owned(),
                reason: "http asset URL must use the same host:port as the test API base"
                    .to_owned(),
            });
        }
    }
    Err(UpdateError::UnsafeUrl {
        url: url.to_owned(),
        reason: "only https asset URLs are allowed".to_owned(),
    })
}

fn http_get(
    url: &str,
    accept: Option<&str>,
    max_bytes: u64,
    archive_limit: bool,
) -> Result<Vec<u8>, UpdateError> {
    let builder = ureq::AgentBuilder::new().timeout_connect(HTTP_CONNECT_TIMEOUT);
    let agent = if archive_limit {
        builder.timeout(HTTP_ARCHIVE_TIMEOUT).build()
    } else {
        builder.timeout(HTTP_REQUEST_TIMEOUT).build()
    };
    let mut request = agent.get(url).set("User-Agent", &user_agent());
    if let Some(accept) = accept {
        request = request.set("Accept", accept);
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            let text = response.status_text().trim();
            let message = if text.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status} {text}")
            };
            return Err(UpdateError::Http {
                url: url.to_owned(),
                message,
            });
        }
        Err(ureq::Error::Transport(transport)) => {
            return Err(UpdateError::Http {
                url: url.to_owned(),
                message: transport.kind().to_string(),
            });
        }
    };
    let status = response.status();
    if !(200..300).contains(&status) {
        return Err(UpdateError::HttpStatus {
            url: url.to_owned(),
            status,
        });
    }
    let reader = response.into_reader();
    let mut body = Vec::new();
    let mut limited = reader.take(max_bytes.saturating_add(1));
    limited
        .read_to_end(&mut body)
        .map_err(|err| UpdateError::Http {
            url: url.to_owned(),
            message: err.to_string(),
        })?;
    if body.len() as u64 > max_bytes {
        if archive_limit {
            return Err(UpdateError::TooLarge { limit: max_bytes });
        }
        return Err(UpdateError::Response {
            url: url.to_owned(),
            message: format!("response is larger than {max_bytes} bytes"),
        });
    }
    Ok(body)
}
