//! Red specification skeleton for packaging (T23): systemd user unit, desktop entry, icon, PKGBUILD.
//!
//! Content checks are contract pins for the skeleton files in `contrib/`.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use hive_testkit::repo_path;

fn read_repo_file(relative: &str) -> String {
    let path = repo_path(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "blocked by T23"]
fn systemd_unit_is_valid_and_has_no_secrets() {
    let unit = read_repo_file("contrib/systemd/hived.service");
    for section in ["[Unit]", "[Service]", "[Install]"] {
        assert!(
            unit.contains(section),
            "hived.service must contain {section}"
        );
    }
    assert!(
        unit.lines().any(|line| {
            let line = line.trim();
            line.starts_with("ExecStart=") && line.contains("hived")
        }),
        "hived.service ExecStart must reference hived"
    );
    assert!(
        unit.lines().any(|line| line.trim().starts_with("Restart=")),
        "hived.service must set Restart="
    );
    assert!(
        unit.contains("WantedBy="),
        "hived.service must define WantedBy= for the user unit"
    );
    let lower = unit.to_lowercase();
    for needle in ["password=", "token=", "secret=", "api_key"] {
        assert!(
            !lower.contains(needle),
            "hived.service must not contain secrets ({needle})"
        );
    }
}

#[test]
#[ignore = "blocked by T23"]
fn desktop_entry_is_valid() {
    let desktop = read_repo_file("contrib/hive.desktop");
    assert!(
        desktop.contains("[Desktop Entry]"),
        "hive.desktop must contain [Desktop Entry]"
    );
    assert!(
        desktop
            .lines()
            .any(|line| line.trim() == "Type=Application"),
        "hive.desktop must set Type=Application"
    );
    assert!(
        desktop
            .lines()
            .any(|line| line.trim_start().starts_with("Name=")),
        "hive.desktop must set Name="
    );
    assert!(
        desktop
            .lines()
            .any(|line| line.trim_start().starts_with("Exec=hive")),
        "hive.desktop must set Exec=hive"
    );
    assert!(
        desktop
            .lines()
            .any(|line| line.trim_start().starts_with("Icon=")),
        "hive.desktop must set Icon="
    );
    assert!(
        desktop
            .lines()
            .any(|line| line.trim_start().starts_with("Categories=")),
        "hive.desktop must set Categories="
    );
}

#[test]
#[ignore = "blocked by T23"]
fn icon_is_svg() {
    let icon = read_repo_file("contrib/hive.svg");
    let trimmed = icon.trim();
    assert!(trimmed.starts_with("<svg"), "hive.svg must start with <svg");
    assert!(trimmed.ends_with("</svg>"), "hive.svg must end with </svg>");
}

#[test]
#[ignore = "blocked by T23"]
fn pkgbuild_builds_and_packages_all_binaries() {
    let pkgbuild = read_repo_file("contrib/PKGBUILD");
    for needle in [
        "pkgname=hive",
        "pkgver=",
        "pkgrel=",
        "arch=(",
        "depends=(",
        "makedepends=(",
    ] {
        assert!(pkgbuild.contains(needle), "PKGBUILD must contain {needle}");
    }
    assert!(
        pkgbuild.contains("source=") || pkgbuild.contains("build()"),
        "PKGBUILD must define source= or build()"
    );
    assert!(
        pkgbuild.contains("cargo build"),
        "PKGBUILD must build the workspace with cargo build"
    );
    assert!(
        pkgbuild.contains("--release") || pkgbuild.contains("release"),
        "PKGBUILD cargo build must use the release profile"
    );

    let package_start = pkgbuild
        .find("package()")
        .expect("PKGBUILD must define package()");
    let package = &pkgbuild[package_start..];
    assert!(
        package.contains("install"),
        "PKGBUILD package() must install artifacts"
    );
    for needle in [
        "hived",
        "hive-cli",
        "hived.service",
        "hive.desktop",
        "hive.svg",
    ] {
        assert!(
            package.contains(needle),
            "PKGBUILD package() must install {needle}"
        );
    }
}

#[test]
#[ignore = "blocked by T23"]
fn pkgbuild_passes_makepkg_printsrcinfo_when_available() {
    let contrib = repo_path("contrib");
    assert!(
        contrib.join("PKGBUILD").is_file(),
        "contrib/PKGBUILD must exist"
    );
    let temp = tempfile::tempdir().expect("tempdir");
    copy_dir(&contrib, temp.path()).expect("copy contrib to tempdir");

    match Command::new("makepkg")
        .arg("--printsrcinfo")
        .current_dir(temp.path())
        .output()
    {
        Ok(output) => assert!(
            output.status.success(),
            "makepkg --printsrcinfo failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            eprintln!("makepkg not in PATH; skipping makepkg --printsrcinfo check");
        }
        Err(err) => panic!("failed to spawn makepkg: {err}"),
    }
}
