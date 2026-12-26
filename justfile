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

[doc('Build and install into /usr')]
install: build
    sudo {{just_executable()}} --justfile {{quote(justfile())}} copy
    -sudo update-desktop-database -q /usr/share/applications
    -sudo update-mime-database /usr/share/mime
    -sudo gtk-update-icon-cache -q /usr/share/icons/hicolor

[doc('Copy the built files, for packages: just root=/tmp/package copy')]
copy:
    install -Dm755 target/release/zestloops {{quote(root)}}/usr/bin/zestloops
    install -Dm755 target/release/zestloops-plugin-host {{quote(root)}}/usr/lib/zestloops/zestloops-plugin-host
    install -Dm644 dist/zestloops.desktop {{quote(root)}}/usr/share/applications/zestloops.desktop
    install -Dm644 dist/zestloops.xml {{quote(root)}}/usr/share/mime/packages/zestloops.xml
    install -Dm644 images/zestloops.svg {{quote(root)}}/usr/share/icons/hicolor/scalable/apps/zestloops.svg
    install -Dm644 images/zestloops.svg {{quote(root)}}/usr/share/icons/hicolor/scalable/mimetypes/application-x-zestloops.svg
    install -Dm644 LICENSE {{quote(root)}}/usr/share/licenses/zestloops/LICENSE
    install -Dm644 crates/plugin-host/LICENSE {{quote(root)}}/usr/share/licenses/zestloops/LICENSE-plugin-host

[doc('Remove the installed files')]
uninstall:
    sudo rm -f /usr/bin/zestloops /usr/share/applications/zestloops.desktop /usr/share/mime/packages/zestloops.xml
    sudo rm -f /usr/share/icons/hicolor/scalable/apps/zestloops.svg /usr/share/icons/hicolor/scalable/mimetypes/application-x-zestloops.svg
    sudo rm -rf /usr/lib/zestloops /usr/share/licenses/zestloops
