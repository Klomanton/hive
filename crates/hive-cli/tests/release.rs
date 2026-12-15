//! Specification skeletons + green contract tests for release deliverables (T24, spec §17):
//! README, architecture doc, ADR, CHANGELOG, CI workflow and license.

use hive_testkit::repo_path;

fn read_repo_file(relative: &str) -> String {
    let path = repo_path(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

#[test]
#[ignore = "blocked by T24"]
fn readme_documents_install_and_limitations() {
    let readme = read_repo_file("README.md");
    let lower = readme.to_lowercase();
    assert!(
        lower.contains("install"),
        "README must contain an installation section"
    );
    assert!(
        lower.contains("limitation")
            || lower.contains("known issue")
            || lower.contains("ограничени"),
        "README must contain a limitations / known issues section"
    );
    assert!(
        lower.contains("subscription") || lower.contains("подписк"),
        "README limitations must mention that subscription auto-switch is absent"
    );
    assert!(
        lower.contains("attachment") || lower.contains("вложен"),
        "README limitations must mention that attachments are not shown"
    );
    assert!(
        lower.contains("worktree"),
        "README limitations must mention that worktree support is absent"
    );
}

#[test]
#[ignore = "blocked by T24"]
fn architecture_doc_is_present() {
    let path = repo_path("docs/architecture.md");
    let metadata = std::fs::metadata(&path)
        .unwrap_or_else(|err| panic!("cannot stat {}: {err}", path.display()));
    assert!(
        metadata.is_file() && metadata.len() > 200,
        "docs/architecture.md must exist and contain more than 200 bytes"
    );
}

#[test]
#[ignore = "blocked by T24"]
fn adr_directory_has_at_least_one_record() {
    let dir = repo_path("docs/adr");
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()));
    let mut found = false;
    for entry in entries {
        let path = entry.expect("read ADR entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
        if text.lines().any(|line| line.trim_start().starts_with('#')) {
            found = true;
            break;
        }
    }
    assert!(
        found,
        "docs/adr must contain at least one .md ADR with a markdown heading"
    );
}

#[test]
#[ignore = "blocked by T24"]
fn changelog_mentions_release_version_and_date() {
    let changelog = read_repo_file("CHANGELOG.md");
    assert!(
        changelog.contains("0.1.0") || changelog.contains("[Unreleased]"),
        "CHANGELOG must mention version 0.1.0 or [Unreleased]"
    );
    assert!(
        changelog.contains("202") || changelog.contains("v0.1.0"),
        "CHANGELOG must contain a date or tag"
    );
}

#[test]
#[ignore = "blocked by T24"]
fn ci_workflow_runs_fmt_clippy_tests_and_build() {
    let ci = read_repo_file(".github/workflows/ci.yml");
    for needle in ["cargo fmt", "clippy", "cargo test", "cargo build"] {
        assert!(
            ci.contains(needle),
            "CI workflow .github/workflows/ci.yml must contain `{needle}`"
        );
    }
}

#[test]
fn license_is_mit() {
    let license = read_repo_file("LICENSE");
    assert!(license.contains("MIT"), "LICENSE must contain MIT");
}
