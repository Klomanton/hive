use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::Config;
use hive_ui::folder_picker::FolderPicker;

fn config_with_roots(roots: Vec<String>) -> Config {
    Config {
        general: General {
            project_roots: roots,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn git_repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
}

#[test]
fn open_lists_visible_dirs_sorted_case_insensitively() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::create_dir(root.path().join("beta")).expect("beta");
    fs::create_dir(root.path().join("alpha")).expect("alpha");
    fs::create_dir(root.path().join("Zeta")).expect("Zeta");
    let repo = git_repo(root.path(), "repo");
    fs::create_dir(root.path().join(".hidden")).expect("hidden");
    fs::write(root.path().join("plain.txt"), "file").expect("plain file");

    let picker = FolderPicker::open(root.path());
    assert!(picker.error().is_none());
    let entries = picker.entries();
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta", "repo", "Zeta"]);
    for entry in entries {
        assert_eq!(entry.path.parent(), Some(root.path()));
        if entry.name == "repo" {
            assert_eq!(entry.path, repo);
            assert!(entry.is_git_repo);
        } else {
            assert!(!entry.is_git_repo);
        }
    }
}

#[test]
fn navigate_into_repo_updates_current_dir_and_entries() {
    let root = tempfile::tempdir().expect("tempdir");
    let repo = git_repo(root.path(), "repo");
    fs::create_dir(repo.join("src")).expect("src");
    fs::create_dir(repo.join("docs")).expect("docs");

    let mut picker = FolderPicker::open(root.path());
    picker.navigate(&repo);

    assert!(picker.error().is_none());
    assert_eq!(
        picker.current_dir(),
        fs::canonicalize(&repo).expect("canonical repo")
    );
    let names: Vec<&str> = picker
        .entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, vec!["docs", "src"]);
}

#[test]
fn up_returns_to_parent_and_is_safe_at_root() {
    let root = tempfile::tempdir().expect("tempdir");
    let repo = git_repo(root.path(), "repo");

    let mut picker = FolderPicker::open(root.path());
    picker.navigate(&repo);
    picker.up();
    assert_eq!(
        picker.current_dir(),
        fs::canonicalize(root.path()).expect("canonical root")
    );

    picker.navigate(Path::new("/"));
    assert_eq!(picker.current_dir(), Path::new("/"));
    for _ in 0..5 {
        picker.up();
    }
    assert_eq!(picker.current_dir(), Path::new("/"));
    assert!(picker.error().is_none());
}

#[test]
fn navigate_to_missing_path_keeps_state_and_submit_recovers() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = root.path().join("alpha");
    fs::create_dir(&alpha).expect("alpha");
    let missing = root.path().join("does-not-exist");

    let mut picker = FolderPicker::open(root.path());
    let before_dir = picker.current_dir().to_path_buf();
    let before_entries = picker.entries().to_vec();

    picker.navigate(&missing);
    let error = picker.error().expect("error for missing path");
    assert!(
        error.contains(&missing.display().to_string()),
        "error: {error}"
    );
    assert_eq!(picker.current_dir(), before_dir.as_path());
    assert_eq!(picker.entries(), before_entries.as_slice());

    picker.set_path_input(alpha.display().to_string());
    assert_eq!(picker.path_input(), alpha.display().to_string());
    picker.submit_path_input();
    assert!(picker.error().is_none());
    assert_eq!(
        picker.current_dir(),
        fs::canonicalize(&alpha).expect("canonical alpha")
    );
}

#[test]
fn open_with_missing_start_falls_back_to_directory() {
    let picker = FolderPicker::open("/nonexistent/hive/folder/picker/start");
    assert!(picker.current_dir().is_dir());
}

#[test]
fn default_start_dir_prefers_existing_root_then_selected_then_fallback() {
    let root = tempfile::tempdir().expect("root tempdir");
    let selected = tempfile::tempdir().expect("selected tempdir");
    let missing = root.path().join("missing-root");

    let config = config_with_roots(vec![root.path().display().to_string()]);
    assert_eq!(
        FolderPicker::default_start_dir(&config, Some(selected.path())),
        root.path()
    );

    let config = config_with_roots(vec![missing.display().to_string()]);
    assert_eq!(
        FolderPicker::default_start_dir(&config, Some(selected.path())),
        selected.path()
    );

    let config = config_with_roots(Vec::new());
    assert!(FolderPicker::default_start_dir(&config, None).is_dir());
}

#[cfg(unix)]
#[test]
fn navigate_to_unreadable_dir_reports_read_failure() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    if let Ok(output) = Command::new("id").arg("-u").output() {
        if output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "0" {
            return;
        }
    }

    let root = tempfile::tempdir().expect("tempdir");
    let locked = root.path().join("locked");
    fs::create_dir(&locked).expect("locked dir");
    let mut picker = FolderPicker::open(root.path());
    assert!(!picker.entries().is_empty());

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod locked");

    picker.navigate(&locked);
    let error = picker.error().expect("read failure error");
    assert!(
        error.contains(hive_ui::i18n::folder_read_failed()),
        "error: {error}"
    );
    assert!(picker.entries().is_empty());

    let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
}
