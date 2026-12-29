//! Clipboard reading through fake `wl-paste` scripts and bracketed-paste encoding.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use hive_ui::clipboard::{paste_bytes, Clipboard, ClipboardContent, ClipboardError, WL_COPY_ENV};
use hive_ui::console::ConsolePane;

/// Serializes tests that create executable scripts while other tests spawn processes: on Linux a
/// concurrently forked child can briefly hold the script's write descriptor, making execve fail
/// with ETXTBSY.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_script(dir: &Path, body: &str) -> PathBuf {
    write_named_script(dir, "wl-paste", body)
}

fn write_named_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write fake script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake script");
    path
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn image_png_is_saved_to_private_file_and_path_returned() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'text/plain;charset=utf-8\nimage/png\n' ;;
  --type) printf 'PNGDATA' ;;
  *) exit 9 ;;
esac"#,
    );
    let clipboard = Clipboard::new(&binary, outdir.path());
    let content = clipboard.read().expect("read clipboard");
    let ClipboardContent::Image(path) = content else {
        panic!("expected image, got {content:?}");
    };
    assert_eq!(fs::read(&path).expect("read saved image"), b"PNGDATA");
    assert_eq!(mode(&path), 0o600, "pasted image must be 0600");
    assert_eq!(path.parent(), Some(outdir.path()));
    let name = path.file_name().expect("file name").to_string_lossy();
    assert!(name.starts_with("hive-paste-"), "name: {name}");
    assert!(name.ends_with(".png"), "name: {name}");
    assert!(name.contains('-'), "name must include pid: {name}");
}

#[test]
fn first_image_mime_is_used_when_png_is_absent() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'image/webp\nimage/jpeg\n' ;;
  --type)
    [ "$2" = "image/webp" ] || exit 8
    printf 'WEBP'
    ;;
  *) exit 9 ;;
esac"#,
    );
    let clipboard = Clipboard::new(&binary, outdir.path());
    let content = clipboard.read().expect("read clipboard");
    let ClipboardContent::Image(path) = content else {
        panic!("expected image, got {content:?}");
    };
    assert!(path
        .file_name()
        .expect("file name")
        .to_string_lossy()
        .ends_with(".webp"));
    assert_eq!(fs::read(&path).expect("read saved image"), b"WEBP");
}

#[test]
fn text_is_returned_without_truncation() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'text/plain;charset=utf-8\n' ;;
  --no-newline) printf '  hello\nworld  ' ;;
  *) exit 9 ;;
esac"#,
    );
    let clipboard = Clipboard::new(&binary, outdir.path());
    let content = clipboard.read().expect("read clipboard");
    assert_eq!(
        content,
        ClipboardContent::Text("  hello\nworld  ".to_owned())
    );
}

#[test]
fn empty_clipboard_is_empty() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(scripts.path(), "exit 0");
    let clipboard = Clipboard::new(&binary, outdir.path());
    assert_eq!(
        clipboard.read().expect("read clipboard"),
        ClipboardContent::Empty
    );
}

#[test]
fn wayland_nothing_is_copied_is_empty_not_error() {
    let _guard = lock();
    let outdir = tempfile::tempdir().expect("output dir");

    // Real wl-paste --list-types with no selection: message and exit code 1.
    let scripts = tempfile::tempdir().expect("script dir");
    let binary = write_script(scripts.path(), "printf 'Nothing is copied\\n' >&2\nexit 1");
    let clipboard = Clipboard::new(&binary, outdir.path());
    assert_eq!(
        clipboard.read().expect("empty selection is not an error"),
        ClipboardContent::Empty
    );

    // Same when only the text read (--no-newline) hits the empty selection.
    let scripts = tempfile::tempdir().expect("script dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'text/plain;charset=utf-8\n' ;;
  --no-newline) printf 'Nothing is copied\n' >&2; exit 1 ;;
  *) exit 9 ;;
esac"#,
    );
    let clipboard = Clipboard::new(&binary, outdir.path());
    assert_eq!(
        clipboard.read().expect("empty selection is not an error"),
        ClipboardContent::Empty
    );
}

#[test]
fn missing_wl_paste_is_unavailable() {
    let _guard = lock();
    let outdir = tempfile::tempdir().expect("output dir");
    let clipboard = Clipboard::new(outdir.path().join("missing-wl-paste"), outdir.path());
    assert_eq!(clipboard.read(), Err(ClipboardError::Unavailable));
}

#[test]
fn failing_wl_paste_is_error_without_output_leak() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(scripts.path(), "printf 'secret-buffer-text'\nexit 1");
    let clipboard = Clipboard::new(&binary, outdir.path());
    assert_eq!(clipboard.read(), Err(ClipboardError::Failed));
    assert_eq!(fs::read_dir(outdir.path()).expect("read dir").count(), 0);
}

#[test]
fn hanging_wl_paste_is_killed_on_timeout() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(scripts.path(), "exec sleep 30");
    let clipboard = Clipboard::new(&binary, outdir.path()).with_timeout(Duration::from_millis(150));
    let started = Instant::now();
    assert_eq!(clipboard.read(), Err(ClipboardError::Timeout));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout must kill the hung process promptly: {:?}",
        started.elapsed()
    );
}

#[test]
fn repeated_image_pastes_get_unique_names_without_overwrite() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'image/png\n' ;;
  --type) printf 'IMG' ;;
  *) exit 9 ;;
esac"#,
    );
    let clipboard = Clipboard::new(&binary, outdir.path());
    let mut paths = Vec::new();
    for _ in 0..3 {
        let content = clipboard.read().expect("read image");
        let ClipboardContent::Image(path) = content else {
            panic!("expected image, got {content:?}");
        };
        paths.push(path);
    }
    assert_ne!(paths[0], paths[1]);
    assert_ne!(paths[1], paths[2]);
    assert_ne!(paths[0], paths[2]);
    for path in &paths {
        assert_eq!(fs::read(path).expect("read saved image"), b"IMG");
        assert_eq!(mode(path), 0o600);
    }
}

#[test]
fn from_env_uses_hive_wl_paste_override() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let binary = write_script(
        scripts.path(),
        r#"case "$1" in
  --list-types) printf 'text/plain\n' ;;
  --no-newline) printf 'from-env' ;;
  *) exit 9 ;;
esac"#,
    );
    let previous = std::env::var_os("HIVE_WL_PASTE");
    std::env::set_var("HIVE_WL_PASTE", &binary);
    let content = Clipboard::from_env().read();
    match previous {
        Some(value) => std::env::set_var("HIVE_WL_PASTE", value),
        None => std::env::remove_var("HIVE_WL_PASTE"),
    }
    assert_eq!(content, Ok(ClipboardContent::Text("from-env".to_owned())));
}

#[test]
fn bracketed_paste_wrapper_follows_vt100_screen_mode() {
    let _guard = lock();
    let mut pane = ConsolePane::new(80, 24);
    assert!(!pane.screen().bracketed_paste());
    let raw = paste_bytes("line one\nline two", pane.screen().bracketed_paste());
    assert_eq!(raw, b"line one\nline two");

    pane.attach_replay(1, b"\x1b[?2004h", 80, 24);
    assert!(pane.screen().bracketed_paste());
    let wrapped = paste_bytes("line one\nline two", pane.screen().bracketed_paste());
    assert_eq!(wrapped, b"\x1b[200~line one\nline two\x1b[201~");
    assert!(pane.feed(2, b"\x1b[?2004l"));
    assert!(!pane.screen().bracketed_paste());
    assert_eq!(
        paste_bytes("plain", pane.screen().bracketed_paste()),
        b"plain"
    );
}

#[test]
fn bracketed_paste_removes_embedded_end_marker() {
    let _guard = lock();
    let wrapped = paste_bytes("before\x1b[201~after\x1b[201~end", true);
    assert_eq!(
        wrapped, b"\x1b[200~beforeafterend\x1b[201~",
        "embedded end markers must not close bracketed paste early"
    );
    // Raw paste is not wrapped and keeps the bytes as-is.
    assert_eq!(
        paste_bytes("before\x1b[201~after", false),
        b"before\x1b[201~after"
    );
}

#[test]
fn image_payload_is_path_plus_space_and_empty_has_none() {
    let _guard = lock();
    let image = ClipboardContent::Image(PathBuf::from("/tmp/hive-paste-x.png"));
    assert_eq!(
        image.payload_text().as_deref(),
        Some("/tmp/hive-paste-x.png ")
    );
    assert_eq!(ClipboardContent::Empty.payload_text(), None);
    assert_eq!(ClipboardContent::Text(String::new()).payload_text(), None);
    assert_eq!(
        ClipboardContent::Text("a\nb".to_owned())
            .payload_text()
            .as_deref(),
        Some("a\nb")
    );
}

#[test]
fn write_text_uses_hive_wl_copy_override_and_copies_exact_text() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let copied = scripts.path().join("copied.txt");
    let binary = write_named_script(
        scripts.path(),
        "wl-copy",
        &format!("cat > '{}'", copied.display()),
    );
    let text = "  hello world\nsecond\tline é  ";
    let previous = std::env::var_os(WL_COPY_ENV);
    std::env::set_var(WL_COPY_ENV, &binary);
    let result = Clipboard::from_env().write_text(text);
    match previous {
        Some(value) => std::env::set_var(WL_COPY_ENV, value),
        None => std::env::remove_var(WL_COPY_ENV),
    }
    assert_eq!(result, Ok(()));
    assert_eq!(fs::read_to_string(&copied).expect("read copied text"), text);
}

#[test]
fn missing_wl_copy_is_unavailable() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let clipboard = Clipboard::new(
        scripts.path().join("missing-wl-paste"),
        outdir.path().to_path_buf(),
    )
    .with_copy_binary(scripts.path().join("missing-wl-copy"));
    assert_eq!(
        clipboard.write_text("data"),
        Err(ClipboardError::Unavailable)
    );
}

#[test]
fn write_text_serializes_rapid_successive_copies() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let log = scripts.path().join("copy-order.log");
    let body = format!(
        r#"text=$(cat)
printf 'start:%s\n' "$text" >> '{}'
[ "$text" = "first" ] && sleep 0.2
printf 'end:%s\n' "$text" >> '{}'"#,
        log.display(),
        log.display()
    );
    let binary = write_named_script(scripts.path(), "wl-copy", &body);
    let clipboard = Clipboard::new(outdir.path().join("wl-paste"), outdir.path().to_path_buf())
        .with_copy_binary(&binary)
        .with_timeout(Duration::from_secs(5));

    let first_clipboard = clipboard.clone();
    let first = std::thread::spawn(move || first_clipboard.write_text("first"));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("start:first")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "first copy never started: {}",
            fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let second_started = Instant::now();
    assert_eq!(clipboard.write_text("second"), Ok(()));
    assert!(
        second_started.elapsed() >= Duration::from_millis(100),
        "second copy must wait for the first copy to finish, took {:?}",
        second_started.elapsed()
    );
    assert_eq!(first.join().expect("first thread"), Ok(()));
    let order = fs::read_to_string(&log).expect("read copy order log");
    assert_eq!(
        order.lines().collect::<Vec<_>>(),
        vec!["start:first", "end:first", "start:second", "end:second",],
        "copies must run and finish in call order"
    );
}

#[test]
fn hanging_wl_copy_is_killed_on_timeout() {
    let _guard = lock();
    let scripts = tempfile::tempdir().expect("script dir");
    let outdir = tempfile::tempdir().expect("output dir");
    let binary = write_named_script(scripts.path(), "wl-copy", "exec sleep 30");
    let clipboard = Clipboard::new(outdir.path().join("wl-paste"), outdir.path().to_path_buf())
        .with_copy_binary(&binary)
        .with_timeout(Duration::from_millis(150));
    let started = Instant::now();
    assert_eq!(
        clipboard.write_text("secret-buffer-text"),
        Err(ClipboardError::Timeout)
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout must kill the hung process promptly: {:?}",
        started.elapsed()
    );
}
