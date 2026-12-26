#!/usr/bin/env bash
# Makes the files people download, for the system it runs on, into dist/ (or the folder given):
#   macOS   papyrus-<v>-macos-universal.dmg      the app, for Apple silicon and Intel
#           papyrus-cli-<v>-macos-universal.tar.gz
#   Linux   papyrus-<v>-linux-<arch>.AppImage    the app in one file
#           papyrus-<v>-linux-<arch>.deb         the app for Debian and Ubuntu
#           papyrus-cli-<v>-linux-<arch>.tar.gz
#
# It needs Rune's packager, of the revision Papyrus is pinned to: scripts/package.sh --rune
# installs it with cargo. The Mac app is signed for no one in particular ("ad hoc") unless
# APPLE_SIGN_IDENTITY names a Developer ID. The Linux files need a glibc as new as the one here.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${1:-}" = --rune ]; then
  rev=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
  exec cargo install --locked --git https://github.com/anomalyco/rune --rev "$rev" rune-cli
fi
command -v rune >/dev/null || { echo "Rune's packager is missing: scripts/package.sh --rune" >&2; exit 1; }

mkdir -p "${1:-dist}"
out=$(cd "${1:-dist}" && pwd)
v=$(sed -n 's/^version = "\(.*\)"/\1/p' apps/desktop/Cargo.toml | head -1)
target=${CARGO_TARGET_DIR:-target}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# archive <name>: papyrus-cli from $work, with the licence.
archive() {
  cp LICENSE "$work/LICENSE"
  tar -C "$work" -czf "$out/$1.tar.gz" papyrus-cli LICENSE
}

# better_deb <from> <to>: Rune's .deb leaves out its folders, the libraries it opens, and what it is.
better_deb() {
  dpkg-deb -R "$1" "$work/deb"
  sed -i '/^Description:/d' "$work/deb/DEBIAN/control"
  cat >> "$work/deb/DEBIAN/control" <<'CONTROL'
Depends: libc6 (>= 2.35), libgcc-s1, libfontconfig1, libvulkan1, libwayland-client0, libx11-6, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: mesa-vulkan-drivers, xdg-utils
Homepage: https://github.com/guillechuma/papyrus
Description: Scientific paper reader, summarizer and knowledge base
 Keeps your papers and what they found, read for you by Claude Code, pi or
 Codex, whichever you have.
CONTROL
  dpkg-deb --build --root-owner-group "$work/deb" "$2"
}

case "$(uname -s)" in
  Darwin)
    export MACOSX_DEPLOYMENT_TARGET=13.0
    both=(aarch64-apple-darwin x86_64-apple-darwin)
    rustup target add "${both[@]}"
    for t in "${both[@]}"; do
      cargo build --release --locked -p papyrus -p papyrus-cli --target "$t"
    done
    for bin in papyrus papyrus-cli; do
      lipo -create "$target/${both[0]}/release/$bin" "$target/${both[1]}/release/$bin" -output "$work/$bin"
    done
    codesign --force --sign "${APPLE_SIGN_IDENTITY:--}" "$work/papyrus-cli"
    rune bundle -p papyrus --bin-path "$work/papyrus" --icon apps/desktop/assets/icon/Papyrus.icon \
      --category public.app-category.education --sign-identity "${APPLE_SIGN_IDENTITY:--}" --format app -o "$work/app"
    # The image shows the app beside Applications, to drag it there.
    mkdir "$work/dmg"
    cp -R "$work/app/Papyrus.app" "$work/dmg/"
    ln -s /Applications "$work/dmg/Applications"
    hdiutil create -quiet -ov -volname Papyrus -srcfolder "$work/dmg" -format UDZO "$out/papyrus-$v-macos-universal.dmg"
    archive "papyrus-cli-$v-macos-universal"
    ;;
  Linux)
    arch=$(uname -m)
    case "$arch" in
      x86_64)
        label=x64
        tool=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        runtime=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
        ;;
      aarch64)
        label=arm64
        tool=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        runtime=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
        ;;
      *) echo "no packages for $arch" >&2; exit 1 ;;
    esac
    fetch() {
      curl -fsSL --retry 5 --retry-all-errors -o "$2" "$1"
      echo "$3  $2" | sha256sum -c --quiet
      chmod +x "$2"
    }
    fetch "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" "$work/appimagetool" "$tool"
    fetch "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" "$work/runtime" "$runtime"
    cargo build --release --locked -p papyrus -p papyrus-cli
    cp "$target/release/papyrus" "$target/release/papyrus-cli" "$work/"
    strip "$work/papyrus" "$work/papyrus-cli"
    # Build machines often have no FUSE, which an AppImage otherwise needs to run.
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$arch rune bundle -p papyrus --bin-path "$work/papyrus" \
      --icon apps/desktop/assets/icon/papyrus.png --category Science --format deb,appimage \
      --appimagetool "$work/appimagetool" --appimage-runtime-file "$work/runtime" -o "$work/app"
    better_deb "$work"/app/*.deb "$out/papyrus-$v-linux-$label.deb"
    cp "$work"/app/*.AppImage "$out/papyrus-$v-linux-$label.AppImage"
    archive "papyrus-cli-$v-linux-$label"
    ;;
  *) echo "no packages for $(uname -s) yet" >&2; exit 1 ;;
esac
ls -l "$out"
