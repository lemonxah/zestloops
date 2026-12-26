root := ""

[doc('Build the release binaries')]
build:
    cargo build --workspace --release

[doc('Run the release build')]
run *arguments: build
    target/release/zeststepper {{arguments}}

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
    install -Dm755 target/release/zeststepper {{quote(root)}}/usr/bin/zeststepper
    install -Dm755 target/release/zeststepper-plugin-host {{quote(root)}}/usr/lib/zeststepper/zeststepper-plugin-host
    install -Dm644 dist/zeststepper.desktop {{quote(root)}}/usr/share/applications/zeststepper.desktop
    install -Dm644 dist/zeststepper.xml {{quote(root)}}/usr/share/mime/packages/zeststepper.xml
    install -Dm644 images/zeststepper.svg {{quote(root)}}/usr/share/icons/hicolor/scalable/apps/zeststepper.svg
    install -Dm644 images/zeststepper.svg {{quote(root)}}/usr/share/icons/hicolor/scalable/mimetypes/application-x-zeststepper.svg
    install -Dm644 LICENSE {{quote(root)}}/usr/share/licenses/zeststepper/LICENSE
    install -Dm644 crates/plugin-host/LICENSE {{quote(root)}}/usr/share/licenses/zeststepper/LICENSE-plugin-host

[doc('Remove the installed files')]
uninstall:
    sudo rm -f /usr/bin/zeststepper /usr/share/applications/zeststepper.desktop /usr/share/mime/packages/zeststepper.xml
    sudo rm -f /usr/share/icons/hicolor/scalable/apps/zeststepper.svg /usr/share/icons/hicolor/scalable/mimetypes/application-x-zeststepper.svg
    sudo rm -rf /usr/lib/zeststepper /usr/share/licenses/zeststepper
