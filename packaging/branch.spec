# Yerel ağaçtan RPM: rpmbuild -bb packaging/branch.spec --define "_srcdir $PWD"
%global debug_package %{nil}
Name:           branch
Version:        0.5.0
Release:        1%{?dist}
Summary:        Git and GitHub client for Linux (GTK4)
License:        MIT
BuildRequires:  cargo rust gcc glib2-devel gtk4-devel openssl-devel dbus-devel pkgconf-pkg-config desktop-file-utils
Requires:       gtk4

%description
Branch: classic Git workflows, GitButler-style virtual branches and GitHub
(publish, clone, pull requests, issues) in a native GTK4 interface.

%prep
%build
cd %{_srcdir}
cargo build --release --locked

%install
cd %{_srcdir}
install -Dm755 target/release/branch %{buildroot}%{_bindir}/branch
install -Dm644 packaging/com.ensignsoft.Branch.desktop %{buildroot}%{_datadir}/applications/com.ensignsoft.Branch.desktop
install -Dm644 packaging/com.ensignsoft.Branch.metainfo.xml %{buildroot}%{_metainfodir}/com.ensignsoft.Branch.metainfo.xml
(cd data/icons && find hicolor -type f -exec install -Dm644 {} %{buildroot}%{_datadir}/icons/{} \;)

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/com.ensignsoft.Branch.desktop

%files
%{_bindir}/branch
%{_datadir}/applications/com.ensignsoft.Branch.desktop
%{_metainfodir}/com.ensignsoft.Branch.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/com.ensignsoft.Branch*
