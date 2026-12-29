# RPM spec for hive, built from the prebuilt binaries staged by
# scripts/package-rpm.sh into the rpmbuild SOURCES directory (hive, hived, hive-cli,
# hived.service, hive.desktop, hive.svg, LICENSE). The version can be
# overridden with `--define "_hive_version X.Y.Z"`.

%{!?_hive_version:%global _hive_version 0.4.1}

# Prebuilt binaries: no stripping/debuginfo and no post-install brp scripts.
%global debug_package %{nil}
%global __os_install_post %{nil}

Name:           hive
Version:        %{_hive_version}
Release:        1
Summary:        Desktop workspace for pi agents
License:        MIT
URL:            https://github.com/Klomanton/hive
Source0:        hive
Source1:        hived
Source2:        hive-cli
Source3:        hived.service
Source4:        hive.desktop
Source5:        hive.svg
Source6:        LICENSE
BuildArch:      x86_64
Requires:       glibc >= 2.35

%description
Hive is a Linux/Wayland desktop workspace for pi agents: projects,
long-lived console sessions in a daemon-owned PTY, session history and
notifications.

%prep

%build

%install
install -Dm755 %{SOURCE0} %{buildroot}/usr/bin/hive
install -Dm755 %{SOURCE1} %{buildroot}/usr/bin/hived
install -Dm755 %{SOURCE2} %{buildroot}/usr/bin/hive-cli
install -Dm644 %{SOURCE3} %{buildroot}/usr/lib/systemd/user/hived.service
install -Dm644 %{SOURCE4} %{buildroot}/usr/share/applications/hive.desktop
install -Dm644 %{SOURCE5} %{buildroot}/usr/share/icons/hicolor/scalable/apps/hive.svg
install -Dm644 %{SOURCE6} %{buildroot}/usr/share/doc/hive/LICENSE

%files
/usr/bin/hive
/usr/bin/hived
/usr/bin/hive-cli
/usr/lib/systemd/user/hived.service
/usr/share/applications/hive.desktop
/usr/share/icons/hicolor/scalable/apps/hive.svg
/usr/share/doc/hive/LICENSE
