%global debug_package %{nil}
%{!?cargo_target:%global cargo_target target}

Name:           zestloops
Version:        0.1.0
Release:        1%{?dist}
Summary:        Pattern-based music production program

License:        GPL-3.0-only AND MIT
URL:            https://github.com/lemonxah/zestloops
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  rust >= 1.97
BuildRequires:  cargo >= 1.97
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  pkgconfig(jack)
BuildRequires:  pkgconfig(lilv-0)
BuildRequires:  pkgconfig(x11)

Requires:       (pipewire-jack-audio-connection-kit or jack-audio-connection-kit)
Requires:       libwayland-client
Requires:       libxkbcommon
Requires:       libxkbcommon-x11
Requires:       mesa-libEGL
Requires:       vulkan-loader
Requires:       libXcursor
Requires:       libXi
Requires:       libXrandr
Requires:       hicolor-icon-theme
Recommends:     pipewire-jack-audio-connection-kit
Recommends:     /usr/bin/ffmpeg
Recommends:     xdg-desktop-portal
Suggests:       lame
Suggests:       zestbay

%description
ZestLoops makes songs from step patterns, notes, audio clips and
automation. It has a mixer, instruments and effects, records sound and
MIDI, and hosts CLAP, VST3, VST2, LV2 and LADSPA plugins.

%prep
%autosetup

%build
export RUSTUP_TOOLCHAIN=stable
export CARGO_TARGET_DIR=%{cargo_target}
export RUSTFLAGS="${RUSTFLAGS/-Cdebuginfo=2/-Cdebuginfo=0}"
cargo build --workspace --release --locked

%install
pkg/stage.sh %{buildroot}%{_prefix} %{cargo_target}/release
strip %{buildroot}%{_bindir}/zestloops %{buildroot}%{_prefix}/lib/zestloops/zestloops-plugin-host
cp crates/plugin-host/LICENSE LICENSE-plugin-host

%files
%license LICENSE LICENSE-plugin-host
%{_bindir}/zestloops
%{_prefix}/lib/zestloops
%{_datadir}/applications/zestloops.desktop
%{_datadir}/mime/packages/zestloops.xml
%{_datadir}/icons/hicolor/scalable/apps/zestloops.svg
%{_datadir}/icons/hicolor/scalable/mimetypes/application-x-zestloops.svg
