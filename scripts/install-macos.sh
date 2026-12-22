#!/bin/sh
# Builds Papyrus and installs it as an app: ~/Applications/Papyrus.app (or the folder given),
# with its icon, signed for this computer. Also installs papyrus-cli with cargo.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
dest=${1:-"$HOME/Applications"}
app="$dest/Papyrus.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/apps/desktop/Cargo.toml" | head -1)

cargo install --locked --path "$root/apps/desktop"
cargo install --locked --path "$root/crates/cli"

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$(command -v papyrus)" "$app/Contents/MacOS/papyrus"
cp "$root/apps/desktop/assets/icon/Papyrus.icns" "$app/Contents/Resources/Papyrus.icns"
# macOS 26 and later take the icon from here: it follows the system's light or dark icons.
cp "$root/apps/desktop/assets/icon/Assets.car" "$app/Contents/Resources/Assets.car"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Papyrus</string>
<key>CFBundleDisplayName</key><string>Papyrus</string>
<key>CFBundleIdentifier</key><string>local.papyrus</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleExecutable</key><string>papyrus</string>
<key>CFBundleIconFile</key><string>Papyrus</string>
<key>CFBundleIconName</key><string>Papyrus</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
# Tell Finder and the Dock the icon changed.
touch "$app"
echo "installed $app"
