use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::Config;
use hive_ui::projects::ProjectList;

fn config_with_root(root: &Path) -> Config {
    Config {
        general: General {
            project_roots: vec![root.display().to_string()],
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

/// UC-1: project roots are scanned and git repositories are listed in sorted order. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn scan_finds_git_repos_sorted() {
    let root = tempfile::tempdir().expect("tempdir");
    let zeta = git_repo(root.path(), "zeta");
    let alpha = git_repo(root.path(), "alpha");

    let list = ProjectList::scan(&config_with_root(root.path()));
    let entries = list.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, alpha);
    assert_eq!(entries[1].path, zeta);
    assert_eq!(entries[0].name, "alpha");
    assert_eq!(entries[1].name, "zeta");
    assert!(entries.iter().all(|entry| entry.valid));
}

/// UC-1: only directories that contain a `.git` entry are projects. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn scan_ignores_non_repo_dirs_and_files() {
    let root = tempfile::tempdir().expect("tempdir");
    let repo = git_repo(root.path(), "repo");
    fs::create_dir(root.path().join("plain")).expect("create plain dir");
    fs::write(root.path().join("notes.txt"), "hello").expect("create file");
    fs::write(root.path().join(".git"), "gitdir: elsewhere\n").expect("create git file");

    let list = ProjectList::scan(&config_with_root(root.path()));
    let entries = list.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, repo);
}

/// UC-1: a missing project directory is marked invalid and a missing root is not fatal. Red
/// skeleton.
#[test]
#[ignore = "blocked by T8"]
fn missing_project_is_invalid_and_missing_root_does_not_panic() {
    let root = tempfile::tempdir().expect("tempdir");
    let missing_root = root.path().join("no-such-root");
    let scanned = ProjectList::scan(&config_with_root(&missing_root));
    assert!(scanned.entries().is_empty());

    let mut list = ProjectList::scan(&config_with_root(root.path()));
    let missing = root.path().join("does-not-exist");
    list.add(missing.clone());
    let entry = list
        .entries()
        .iter()
        .find(|entry| entry.path == missing)
        .expect("added project is listed");
    assert!(!entry.valid);
}

/// UC-1: adding and removing a project updates the in-memory list. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn add_and_remove_persist_in_memory() {
    let root = tempfile::tempdir().expect("tempdir");
    let repo = git_repo(root.path(), "repo");
    let empty_root = tempfile::tempdir().expect("tempdir");
    let mut list = ProjectList::scan(&config_with_root(empty_root.path()));
    assert!(list.entries().is_empty());

    list.add(repo.clone());
    assert_eq!(list.entries().len(), 1);
    assert_eq!(list.entries()[0].path, repo);

    list.remove(repo.clone());
    assert!(list.entries().is_empty());
}
