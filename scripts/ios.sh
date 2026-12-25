#!/usr/bin/env bash
# Build Papyrus for iOS, from the same crate as the desktop app.
#
#   scripts/ios.sh                      build, install and open it in the booted simulator
#   scripts/ios.sh --bundle-only        build the simulator bundle only
#   scripts/ios.sh --device --sign "Apple Development: …" --provisioning-profile FILE
#                                       build for an iPhone or iPad (anything after --device
#                                       goes to Rune's bundler; see IOS.md in Rune)
#
# Rune's own bundler (scripts/ios-app, at the revision Papyrus is pinned to) makes the .app.
# PAPYRUS_BUNDLE_ID sets the bundle id.
set -euo pipefail
cd "$(dirname "$0")/.."

mode=sim profile=debug install=1 extra=()
case "${1:-}" in
  --bundle-only) install=0; shift ;;
  --device) mode=device profile=release install=0; shift; extra=("$@") ;;
  "") ;;
  *) sed -n '2,13p' "$0"; exit 2 ;;
esac

min=16.0
bundle="${PAPYRUS_BUNDLE_ID:-app.papyrus.reader}"
version=$(awk -F'"' '/^version/{print $2; exit}' apps/desktop/Cargo.toml)
rune=$(cargo metadata --format-version 1 | python3 -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "rune-kit":
        d = os.path.dirname(p["manifest_path"])
        print(os.path.dirname(os.path.dirname(d)))')

# ".noindex" keeps Spotlight from listing this build beside the Mac app.
out=target/ios.noindex
mkdir -p "$out"
sed -e "s/@BUNDLE_ID@/$bundle/" -e "s/@VERSION@/$version/" -e "s/@MIN_OS@/$min/" apps/desktop/ios/Info.plist > "$out/Info.plist"

target=aarch64-apple-ios-sim
[ "$mode" = device ] && target=aarch64-apple-ios
flags=(-p papyrus --target "$target")
[ "$profile" = release ] && flags+=(--release)
IPHONEOS_DEPLOYMENT_TARGET=$min cargo build "${flags[@]}"

args=(--manifest-path "$PWD/Cargo.toml" -p papyrus --name Papyrus --bundle-id "$bundle" --version "$version" --deployment-target "$min" --target "$mode"
  --binary "target/$target/$profile/papyrus" --info-plist "$out/Info.plist" --out "$out/$mode")
[ -f apps/desktop/ios/icon.png ] && args+=(--icon apps/desktop/ios/icon.png)
"$rune/scripts/ios-app" "${args[@]}" ${extra[@]+"${extra[@]}"}

# The layered icon follows the light or dark setting. Rune's bundler doesn't know the format, so
# it goes in afterwards, and the app is signed again as the bundler signed it.
app="$out/$mode/Papyrus.app"
platform=iphonesimulator sign=-
if [ "$mode" = device ]; then
  platform=iphoneos sign=
  for ((i = 0; i < ${#extra[@]}; i++)); do
    [ "${extra[i]}" = --sign ] && sign="${extra[i + 1]:-}"
  done
fi
icon="$PWD/$out/icon" # actool wants whole paths
mkdir -p "$icon"
xcrun actool "$PWD/apps/desktop/assets/icon/Papyrus.icon" --compile "$icon" --platform "$platform" \
  --minimum-deployment-target "$min" --target-device iphone --target-device ipad \
  --app-icon Papyrus --output-partial-info-plist "$icon/icon.plist" >/dev/null
cp "$icon/Assets.car" "$app/Assets.car"
if [ -n "$sign" ]; then
  codesign --force --sign "$sign" --preserve-metadata=identifier,entitlements,flags "$app"
  codesign --verify --strict "$app"
fi

if [ "$install" = 1 ]; then
  xcrun simctl install booted "$app"
  xcrun simctl launch booted "$bundle"
fi
