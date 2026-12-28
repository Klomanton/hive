//! Contract tests for the release packaging scripts and the release workflow.
//!
//! No network access and no root are required: package scripts run on temporary
//! fake binaries, and the .deb/.rpm tests are skipped when the packaging tool
//! is not installed.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hive_testkit::repo_path;

/// Reads the workspace version from `[workspace.package]` in the root Cargo.toml.
fn workspace_version() -> String {
    let text = fs::read_to_string(repo_path("Cargo.toml")).expect("read Cargo.toml");
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[workspace.package]";
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(rest) = line.strip_prefix("version") {
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                return value.trim().trim_matches('"').to_string();
            }
        }
    }
    panic!("Cargo.toml must define `version` in [workspace.package]");
}

fn script_path(name: &str) -> PathBuf {
    repo_path(format!("scripts/{name}"))
}

fn run_script(name: &str, args: &[&str]) -> Output {
    Command::new(script_path(name))
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("failed to run scripts/{name}: {err}"))
}

fn assert_success(output: &Output, context: &str) {
    assert!(
        output.status.success(),
        "{context} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn tool_in_path(tool: &str) -> bool {
    match Command::new(tool).arg("--version").output() {
        Ok(_) => true,
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(_) => false,
    }
}

/// Writes three fake executables into a temp dir and returns the dir.
fn fake_bin_dir(temp: &Path) -> PathBuf {
    let bin_dir = temp.join("bin");
    fs::create_dir_all(&bin_dir).expect("create fake bin dir");
    for name in ["hive", "hived", "hive-cli"] {
        let path = bin_dir.join(name);
        fs::write(&path, format!("#!/bin/sh\necho fake {name}\n")).expect("write fake binary");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake binary");
    }
    bin_dir
}

#[test]
fn release_packaging_scripts_exist_are_executable_and_valid_bash() {
    for name in [
        "package-tarball.sh",
        "package-deb.sh",
        "package-rpm.sh",
        "check-release-version.sh",
        "release-notes.sh",
    ] {
        let path = script_path(name);
        assert!(path.is_file(), "missing {}", path.display());
        let mode = fs::metadata(&path)
            .unwrap_or_else(|err| panic!("stat {}: {err}", path.display()))
            .permissions()
            .mode();
        assert!(
            mode & 0o111 != 0,
            "scripts/{name} must be executable (mode {mode:o})"
        );
        let syntax = Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output()
            .unwrap_or_else(|err| panic!("run bash -n scripts/{name}: {err}"));
        assert!(
            syntax.status.success(),
            "bash -n scripts/{name} failed: {}",
            String::from_utf8_lossy(&syntax.stderr)
        );
    }
}

#[test]
fn rpm_spec_exists_with_required_metadata() {
    let version = workspace_version();
    let spec =
        fs::read_to_string(repo_path("contrib/rpm/hive.spec")).expect("read contrib/rpm/hive.spec");
    let default_version = format!("%{{!?_hive_version:%global _hive_version {version}}}");
    for needle in [
        "Name:",
        "Version:",
        "Release:",
        "Summary:",
        "License:        MIT",
        "URL:            https://github.com/Klomanton/hive",
        "BuildArch:      x86_64",
        default_version.as_str(),
        "%description",
        "%install",
        "%files",
        "/usr/bin/hive",
        "/usr/bin/hived",
        "/usr/bin/hive-cli",
        "/usr/lib/systemd/user/hived.service",
        "/usr/share/applications/hive.desktop",
        "/usr/share/icons/hicolor/scalable/apps/hive.svg",
        "/usr/share/doc/hive/LICENSE",
    ] {
        assert!(spec.contains(needle), "hive.spec must contain `{needle}`");
    }
}

#[test]
fn check_release_version_accepts_current_version_and_rejects_mismatches() {
    let version = workspace_version();

    let ok = run_script("check-release-version.sh", &[&format!("v{version}")]);
    assert_success(&ok, "check-release-version.sh v<current>");
    assert_eq!(
        String::from_utf8_lossy(&ok.stdout).trim(),
        version,
        "check-release-version.sh must print the version on success"
    );

    for bad in ["v9.9.9", "garbage", "v0.2", &version.clone(), "v1.2.3.4"] {
        let output = run_script("check-release-version.sh", &[bad]);
        assert!(
            !output.status.success(),
            "check-release-version.sh {bad} must fail"
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "check-release-version.sh {bad} must exit with code 1"
        );
        assert!(
            !String::from_utf8_lossy(&output.stderr).trim().is_empty(),
            "check-release-version.sh {bad} must print an error to stderr"
        );
    }
}

#[test]
fn check_release_version_rejects_rpm_spec_default_mismatch() {
    let version = workspace_version();
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    fs::create_dir_all(root.join("scripts")).expect("create scripts dir");
    fs::create_dir_all(root.join("contrib/rpm")).expect("create contrib/rpm dir");
    fs::copy(
        script_path("check-release-version.sh"),
        root.join("scripts/check-release-version.sh"),
    )
    .expect("copy check-release-version.sh");
    fs::write(
        root.join("Cargo.toml"),
        format!("[workspace.package]\nversion = \"{version}\"\n"),
    )
    .expect("write Cargo.toml");
    fs::write(root.join("contrib/PKGBUILD"), format!("pkgver={version}\n"))
        .expect("write PKGBUILD");
    fs::write(
        root.join("contrib/rpm/hive.spec"),
        "%{!?_hive_version:%global _hive_version 9.9.9}\n",
    )
    .expect("write hive.spec");

    let output = Command::new("bash")
        .arg(root.join("scripts/check-release-version.sh"))
        .arg(format!("v{version}"))
        .output()
        .expect("run check-release-version.sh in fake repo");
    assert_eq!(
        output.status.code(),
        Some(1),
        "mismatched hive.spec default must fail"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("hive.spec") && stderr.contains("9.9.9"),
        "error must mention hive.spec and its default version:\n{stderr}"
    );
}

#[test]
fn release_notes_extracts_changelog_section_and_falls_back() {
    let version = workspace_version();

    let notes = run_script("release-notes.sh", &[&version]);
    assert_success(&notes, "release-notes.sh <current>");
    let stdout = String::from_utf8_lossy(&notes.stdout);
    assert!(
        !stdout.trim().is_empty(),
        "release-notes.sh must print non-empty notes"
    );
    assert!(
        stdout.contains(&version),
        "release notes must mention {version}:\n{stdout}"
    );
    assert_eq!(
        stdout.matches("## [").count(),
        1,
        "release notes must contain only the section for {version}:\n{stdout}"
    );
    assert!(
        stdout.starts_with(&format!("## [{version}]")),
        "release notes must start with the `## [{version}]` heading:\n{stdout}"
    );

    let fallback = run_script("release-notes.sh", &["9.9.9"]);
    assert_success(&fallback, "release-notes.sh nonexistent version");
    let fallback_stdout = String::from_utf8_lossy(&fallback.stdout);
    assert!(
        !fallback_stdout.trim().is_empty(),
        "release-notes.sh fallback must be non-empty"
    );
    assert!(
        fallback_stdout.contains("9.9.9"),
        "release-notes.sh fallback must mention the version:\n{fallback_stdout}"
    );
}

#[test]
fn package_tarball_creates_expected_layout_and_permissions() {
    let version = workspace_version();
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = fake_bin_dir(temp.path());
    let out_dir = temp.path().join("out");

    let output = Command::new(script_path("package-tarball.sh"))
        .args([
            version.as_str(),
            bin_dir.to_str().expect("bin dir utf8"),
            out_dir.to_str().expect("out dir utf8"),
        ])
        .current_dir(temp.path())
        .output()
        .expect("run package-tarball.sh");
    assert_success(&output, "package-tarball.sh");

    let archive = out_dir.join(format!("hive-{version}-linux-x86_64.tar.gz"));
    assert!(
        archive.is_file(),
        "package-tarball.sh must create {}",
        archive.display()
    );

    let listing = Command::new("tar")
        .arg("-tzf")
        .arg(&archive)
        .output()
        .expect("run tar -tzf");
    assert_success(&listing, "tar -tzf");
    let mut entries: Vec<String> = String::from_utf8_lossy(&listing.stdout)
        .lines()
        .filter(|line| !line.ends_with('/'))
        .map(str::to_string)
        .collect();
    entries.sort();
    let mut expected: Vec<String> = [
        "LICENSE",
        "README.md",
        "bin/hive",
        "bin/hive-cli",
        "bin/hived",
        "lib/systemd/user/hived.service",
        "share/applications/hive.desktop",
        "share/icons/hicolor/scalable/apps/hive.svg",
    ]
    .iter()
    .map(|rel| format!("hive-{version}/{rel}"))
    .collect();
    expected.sort();
    assert_eq!(
        entries, expected,
        "tarball must contain exactly the expected paths under hive-{version}/"
    );

    let extract = temp.path().join("extract");
    fs::create_dir_all(&extract).expect("create extract dir");
    let unpack = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&extract)
        .output()
        .expect("run tar -xzf");
    assert_success(&unpack, "tar -xzf");

    let top = extract.join(format!("hive-{version}"));
    for bin in ["hive", "hived", "hive-cli"] {
        let path = top.join("bin").join(bin);
        let mode = fs::metadata(&path)
            .unwrap_or_else(|err| panic!("stat {}: {err}", path.display()))
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o755,
            "{}: {bin} must be mode 0755, got {:o}",
            path.display(),
            mode & 0o777
        );
    }
    let license = top.join("LICENSE");
    let readme = top.join("README.md");
    assert!(license.is_file(), "tarball must contain LICENSE");
    assert!(readme.is_file(), "tarball must contain README.md");
    assert_eq!(
        fs::read_to_string(&license).expect("read extracted LICENSE"),
        fs::read_to_string(repo_path("LICENSE")).expect("read repo LICENSE"),
        "tarball LICENSE must match the repository LICENSE"
    );
    assert!(
        fs::metadata(&readme).expect("stat README.md").len() > 0,
        "tarball README.md must be non-empty"
    );
}

#[test]
fn package_tarball_fails_with_code_one_when_input_is_missing() {
    let version = workspace_version();
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = temp.path().join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");
    for name in ["hive", "hived"] {
        let path = bin_dir.join(name);
        fs::write(&path, "#!/bin/sh\n").expect("write fake binary");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let out_dir = temp.path().join("out");

    let output = Command::new(script_path("package-tarball.sh"))
        .args([
            version.as_str(),
            bin_dir.to_str().expect("bin dir utf8"),
            out_dir.to_str().expect("out dir utf8"),
        ])
        .output()
        .expect("run package-tarball.sh");
    assert_eq!(
        output.status.code(),
        Some(1),
        "package-tarball.sh must exit 1 when hive-cli is missing"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("hive-cli"),
        "error must name the missing file:\n{stderr}"
    );
    assert!(
        !out_dir
            .join(format!("hive-{version}-linux-x86_64.tar.gz"))
            .exists(),
        "no archive must be produced on failure"
    );
}

#[test]
fn package_deb_reports_missing_dpkg_deb_clearly() {
    let version = workspace_version();
    let output = Command::new("/bin/bash")
        .arg(script_path("package-deb.sh"))
        .args([version.as_str(), "/nonexistent-bin", "/nonexistent-out"])
        .env("PATH", "/nonexistent-path")
        .output()
        .expect("run package-deb.sh without dpkg-deb in PATH");
    assert_eq!(
        output.status.code(),
        Some(1),
        "package-deb.sh must exit 1 when dpkg-deb is unavailable"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("dpkg-deb"),
        "error must mention dpkg-deb:\n{stderr}"
    );
}

#[test]
fn package_rpm_reports_missing_rpmbuild_clearly() {
    let version = workspace_version();
    let output = Command::new("/bin/bash")
        .arg(script_path("package-rpm.sh"))
        .args([version.as_str(), "/nonexistent-bin", "/nonexistent-out"])
        .env("PATH", "/nonexistent-path")
        .output()
        .expect("run package-rpm.sh without rpmbuild in PATH");
    assert_eq!(
        output.status.code(),
        Some(1),
        "package-rpm.sh must exit 1 when rpmbuild is unavailable"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("rpmbuild"),
        "error must mention rpmbuild:\n{stderr}"
    );
}

#[test]
fn package_deb_builds_valid_package_when_dpkg_deb_is_available() {
    if !tool_in_path("dpkg-deb") {
        eprintln!("dpkg-deb not in PATH; skipping .deb packaging check");
        return;
    }
    let version = workspace_version();
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = fake_bin_dir(temp.path());
    let out_dir = temp.path().join("out");

    let output = Command::new(script_path("package-deb.sh"))
        .args([
            version.as_str(),
            bin_dir.to_str().expect("bin dir utf8"),
            out_dir.to_str().expect("out dir utf8"),
        ])
        .current_dir(temp.path())
        .output()
        .expect("run package-deb.sh");
    assert_success(&output, "package-deb.sh");

    let deb = out_dir.join(format!("hive_{version}-1_amd64.deb"));
    assert!(
        deb.is_file(),
        "package-deb.sh must create {}",
        deb.display()
    );

    let info = Command::new("dpkg-deb")
        .arg("-I")
        .arg(&deb)
        .output()
        .expect("run dpkg-deb -I");
    assert_success(&info, "dpkg-deb -I");
    let info_text = String::from_utf8_lossy(&info.stdout);
    for needle in [
        "Package: hive",
        &format!("Version: {version}-1"),
        "Architecture: amd64",
        "Section: utils",
        "Priority: optional",
        "libc6 (>= 2.35)",
        "libgcc-s1",
        "Maintainer: hive maintainers <klomanton@users.noreply.github.com>",
        "Homepage: https://github.com/Klomanton/hive",
        "Description:",
    ] {
        assert!(
            info_text.contains(needle),
            "dpkg-deb -I output must contain `{needle}`:\n{info_text}"
        );
    }

    let contents = Command::new("dpkg-deb")
        .arg("-c")
        .arg(&deb)
        .output()
        .expect("run dpkg-deb -c");
    assert_success(&contents, "dpkg-deb -c");
    let contents_text = String::from_utf8_lossy(&contents.stdout);
    for needle in [
        "./usr/bin/hive",
        "./usr/bin/hived",
        "./usr/bin/hive-cli",
        "./usr/lib/systemd/user/hived.service",
        "./usr/share/applications/hive.desktop",
        "./usr/share/icons/hicolor/scalable/apps/hive.svg",
        "./usr/share/doc/hive/LICENSE",
    ] {
        assert!(
            contents_text.contains(needle),
            "dpkg-deb -c output must contain `{needle}`:\n{contents_text}"
        );
    }

    let control_dir = temp.path().join("control");
    fs::create_dir_all(&control_dir).expect("create control dir");
    let extract_control = Command::new("dpkg-deb")
        .arg("-e")
        .arg(&deb)
        .arg(&control_dir)
        .output()
        .expect("run dpkg-deb -e");
    assert_success(&extract_control, "dpkg-deb -e");
    let control_files: Vec<String> = fs::read_dir(&control_dir)
        .expect("read control dir")
        .map(|entry| {
            entry
                .expect("control entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for forbidden in ["preinst", "postinst", "prerm", "postrm"] {
        assert!(
            !control_files.iter().any(|name| name == forbidden),
            "the .deb must not contain maintainer script {forbidden}: {control_files:?}"
        );
    }
}

#[test]
fn package_rpm_builds_valid_package_when_rpmbuild_is_available() {
    if !tool_in_path("rpmbuild") {
        eprintln!("rpmbuild not in PATH; skipping .rpm packaging check");
        return;
    }
    if !tool_in_path("rpm") {
        eprintln!("rpm not in PATH; skipping .rpm packaging check");
        return;
    }
    let version = workspace_version();
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = fake_bin_dir(temp.path());
    let out_dir = temp.path().join("out");

    let output = Command::new(script_path("package-rpm.sh"))
        .args([
            version.as_str(),
            bin_dir.to_str().expect("bin dir utf8"),
            out_dir.to_str().expect("out dir utf8"),
        ])
        .current_dir(temp.path())
        .output()
        .expect("run package-rpm.sh");
    assert_success(&output, "package-rpm.sh");

    let rpm = out_dir.join(format!("hive-{version}-1.x86_64.rpm"));
    assert!(
        rpm.is_file(),
        "package-rpm.sh must create {}",
        rpm.display()
    );

    let query = Command::new("rpm")
        .arg("-qlp")
        .arg(&rpm)
        .output()
        .expect("run rpm -qlp");
    assert_success(&query, "rpm -qlp");
    let query_text = String::from_utf8_lossy(&query.stdout);
    for needle in [
        "/usr/bin/hive",
        "/usr/bin/hived",
        "/usr/bin/hive-cli",
        "/usr/lib/systemd/user/hived.service",
        "/usr/share/applications/hive.desktop",
        "/usr/share/icons/hicolor/scalable/apps/hive.svg",
        "/usr/share/doc/hive/LICENSE",
    ] {
        assert!(
            query_text.lines().any(|line| line.trim() == needle),
            "rpm -qlp output must contain `{needle}`:\n{query_text}"
        );
    }

    let info = Command::new("rpm")
        .args(["-qip", "--nosignature"])
        .arg(&rpm)
        .output()
        .expect("run rpm -qip");
    assert_success(&info, "rpm -qip");
    let info_text = String::from_utf8_lossy(&info.stdout);
    for needle in [
        "Name        : hive",
        &format!("Version     : {version}"),
        "Release     : 1",
        "Architecture: x86_64",
        "License     : MIT",
        "URL         : https://github.com/Klomanton/hive",
        "Summary     :",
    ] {
        assert!(
            info_text.contains(needle),
            "rpm -qip output must contain `{needle}`:\n{info_text}"
        );
    }
}

/// Returns the indented YAML block of a top-level workflow job, from `  <name>:` up to the
/// next line starting with exactly two spaces and ending with `:`.
fn workflow_job<'a>(workflow: &'a str, name: &str) -> &'a str {
    let header = format!("  {name}:");
    let lines: Vec<&str> = workflow.lines().collect();
    let start = lines
        .iter()
        .position(|line| *line == header)
        .unwrap_or_else(|| panic!("release.yml must define job `{name}`"));
    let mut end = lines.len();
    for (offset, line) in lines[start + 1..].iter().enumerate() {
        if let Some(rest) = line.strip_prefix("  ") {
            if !rest.starts_with(' ') && rest.trim_end().ends_with(':') {
                end = start + 1 + offset;
                break;
            }
        }
    }
    &workflow[lines[..start].iter().map(|l| l.len() + 1).sum::<usize>()
        ..lines[..end].iter().map(|l| l.len() + 1).sum::<usize>()]
}

fn job_needs(job: &str) -> Vec<String> {
    let mut needs = Vec::new();
    let mut collecting = false;
    for line in job.lines() {
        if collecting {
            let trimmed = line.trim();
            if let Some(item) = trimmed.strip_prefix("- ") {
                needs.push(item.trim().to_owned());
                continue;
            }
            if !trimmed.is_empty() {
                collecting = false;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("    needs:") {
            let rest = rest.trim();
            if rest.is_empty() {
                collecting = true;
            } else if let Some(list) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                needs.extend(
                    list.split(',')
                        .map(|item| item.trim().to_owned())
                        .filter(|item| !item.is_empty()),
                );
            } else {
                needs.push(rest.to_owned());
            }
        }
    }
    needs
}

#[test]
fn release_workflow_builds_all_artifacts_and_publishes_release() {
    let workflow = fs::read_to_string(repo_path(".github/workflows/release.yml"))
        .expect("read .github/workflows/release.yml");
    for needle in [
        "tags:",
        "'v*'",
        "workflow_dispatch:",
        "contents: read",
        "contents: write",
        "check-release-version.sh",
        "test-foundation.sh",
        "linux-tarball:",
        "cargo build --release --locked -p hive-ui -p hive-daemon -p hive-cli",
        "package-tarball.sh",
        "ubuntu-22.04",
        "arch-package:",
        "archlinux:base-devel",
        "makepkg",
        "deb-package:",
        "package-deb.sh",
        "rpm-package:",
        "rpmbuild",
        "package-rpm.sh",
        "release:",
        "needs:",
        "download-artifact",
        "upload-artifact",
        "SHA256SUMS",
        "sha256sum",
        "release-notes.sh",
        "gh release create",
        "gh release upload",
        "--clobber",
        "hive $VERSION",
        "secrets.GITHUB_TOKEN",
    ] {
        assert!(
            workflow.contains(needle),
            "release.yml must contain `{needle}`"
        );
    }

    for job_name in ["deb-package", "rpm-package"] {
        let job = workflow_job(&workflow, job_name);
        let needs = job_needs(job);
        assert!(
            needs.iter().any(|need| need == "linux-tarball"),
            "{job_name} must have `needs: linux-tarball`: {needs:?}\n{job}"
        );
        assert!(
            job.contains("actions/download-artifact@v4") && job.contains("name: tarball"),
            "{job_name} must download the tarball artifact:\n{job}"
        );
        assert!(
            job.contains("hive-${VERSION}-linux-x86_64.tar.gz"),
            "{job_name} must unpack the versioned tarball artifact:\n{job}"
        );
        for bin in ["hive", "hived", "hive-cli"] {
            assert!(
                job.contains(&format!("unpacked/hive-${{VERSION}}/bin/{bin}")),
                "{job_name} must copy bin/{bin} from the unpacked tarball:\n{job}"
            );
        }
    }

    let release_needs = job_needs(workflow_job(&workflow, "release"));
    for dependency in [
        "verify",
        "linux-tarball",
        "arch-package",
        "deb-package",
        "rpm-package",
    ] {
        assert!(
            release_needs.iter().any(|need| need == dependency),
            "release job must need {dependency}: {release_needs:?}"
        );
    }
}
