root := ""

[doc('Build the release binaries')]
build:
    cargo build --workspace --release

[doc('Run the release build')]
run *arguments: build
    target/release/zestloops {{arguments}}

[doc('Run all tests')]
test:
    cargo test --workspace

[doc('Run the tests that need ZestKeys or other plugins installed on this machine')]
test-installed:
    cargo test --workspace -- --ignored

[doc('Check the code with clippy')]
lint:
    cargo clippy --workspace --all-targets -- -D warnings

[doc('Draw the pictures of the README again from a built-in demo song. Needs ImageMagick')]
screenshots:
    pkg/screenshots.sh

[doc('What a release must pass')]
preflight: test lint

[doc('Run on dev: test, set the version, push and open the pull request into main. Merging it makes GitHub tag, release and build the packages: just release 0.2.0 "message"')]
release version message="":
    pkg/release.sh {{quote(version)}} {{quote(message)}}

[doc('Update the AUR package zestloops, or zestloops-dev from the latest dev build: just aur zestloops-dev. Options: --build, --no-push')]
aur package="zestloops" *options:
    pkg/release-aur.sh {{package}} {{options}}

[doc('Build a .deb in a container (podman or docker) into target/deb')]
deb image="debian:12":
    pkg/deb/build-deb.sh --container {{image}}

[doc('Build an .rpm in a container into target/rpm')]
rpm image="fedora:latest":
    pkg/rpm/build-rpm.sh --container {{image}}

[doc('Build an AppImage in a container into target/appimage')]
appimage:
    pkg/appimage/build-appimage.sh

[doc('Build and install into /usr')]
install: build
    sudo {{just_executable()}} --justfile {{quote(justfile())}} copy
    -sudo update-desktop-database -q /usr/share/applications
    -sudo update-mime-database /usr/share/mime
    -sudo gtk-update-icon-cache -q /usr/share/icons/hicolor

[doc('Copy the built files, for packages: just root=/tmp/package copy')]
copy:
    pkg/stage.sh {{quote(root)}}/usr target/release
    install -Dm644 LICENSE {{quote(root)}}/usr/share/licenses/zestloops/LICENSE
    install -Dm644 crates/plugin-host/LICENSE {{quote(root)}}/usr/share/licenses/zestloops/LICENSE-plugin-host

[doc('Remove the installed files')]
uninstall:
    sudo rm -f /usr/bin/zestloops /usr/share/applications/zestloops.desktop /usr/share/mime/packages/zestloops.xml
    sudo rm -f /usr/share/icons/hicolor/scalable/apps/zestloops.svg /usr/share/icons/hicolor/scalable/mimetypes/application-x-zestloops.svg
    sudo rm -rf /usr/lib/zestloops /usr/share/licenses/zestloops
