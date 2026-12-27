//! Specification skeletons + green contract tests for release deliverables (T24, spec §17):
//! README, architecture doc, ADR, CHANGELOG, CI workflow and license.

use hive_testkit::repo_path;

fn read_repo_file(relative: &str) -> String {
    let path = repo_path(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

#[test]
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

/// Reads the workspace version from the `[workspace.package]` section of the repo `Cargo.toml`.
fn workspace_version(cargo_toml: &str) -> String {
    let mut in_workspace_package = false;
    for line in cargo_toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_workspace_package = line == "[workspace.package]";
            continue;
        }
        if !in_workspace_package {
            continue;
        }
        if let Some(rest) = line.strip_prefix("version") {
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    return value.to_string();
                }
            }
        }
    }
    panic!("Cargo.toml must define `version` in [workspace.package]");
}

#[test]
fn changelog_mentions_release_version_and_date() {
    let version = workspace_version(&read_repo_file("Cargo.toml"));
    let changelog = read_repo_file("CHANGELOG.md");
    let heading_prefix = format!("## [{version}] - ");
    let date = changelog
        .lines()
        .filter_map(|line| line.strip_prefix(&heading_prefix))
        .map(str::trim)
        .next()
        .unwrap_or_else(|| {
            panic!("CHANGELOG must contain a dated release heading `## [{version}] - YYYY-MM-DD`")
        });
    assert!(
        is_iso_date(date),
        "CHANGELOG release heading for {version} must use a YYYY-MM-DD date, got `{date}`"
    );
    let link = format!("[{version}]: https://github.com/Klomanton/hive/releases/tag/v{version}");
    assert!(
        changelog.lines().any(|line| line.trim() == link),
        "CHANGELOG must contain the release link reference `{link}`"
    );
}

/// Returns true for a `YYYY-MM-DD` date with an in-range month and day.
fn is_iso_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return false;
    }
    let month: u32 = date[5..7].parse().unwrap_or(0);
    let day: u32 = date[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

#[test]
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
