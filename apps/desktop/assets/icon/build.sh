#!/bin/sh
# Builds the icon files from Papyrus.icon (open it in Icon Composer; render.js draws its pages):
#   Assets.car            macOS 26 and later: follows the light, dark, clear or tinted setting
#   Papyrus.icns          older macOS: the dark icon, with small.png's fewer pages up to 64 px
#   papyrus.png           the dark icon, as a picture (1024 px)
#   ../../ios/icon.png    older iOS: to the edges and opaque; iOS rounds it (1024 px)
# scripts/ios.sh compiles Papyrus.icon for newer iOS itself.
# Needs Xcode 26 or later and ImageMagick (brew install imagemagick).
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
xcrun actool "$PWD/Papyrus.icon" --compile "$work" --platform macosx --minimum-deployment-target 26.0 \
  --app-icon Papyrus --output-partial-info-plist "$work/p.plist" --errors --warnings >/dev/null
cp "$work/Assets.car" Assets.car

magick -size 1024x1024 gradient:'#202021-#0c0c0d' "$work/black.png"
magick "$work/black.png" Papyrus.icon/Assets/pages.png -composite -alpha off -strip ../../ios/icon.png
# On older macOS the picture brings its own rounded tile, 824 px of the 1024, and shadow.
magick -size 824x824 xc:black -fill white -draw "roundrectangle 0,0 823,823 185,185" "$work/mask.png"
tile() { # tile DRAWING OUT
  magick "$work/black.png" "$1" -composite -alpha off -resize 824x824 "$work/art.png"
  magick "$work/art.png" "$work/mask.png" -alpha off -compose CopyOpacity -composite "$work/tile.png"
  magick -size 1024x1024 xc:none \
    \( "$work/tile.png" -background black -shadow 30x14+0+0 \) -gravity center -geometry +0+10 -compose over -composite \
    "$work/tile.png" -gravity center -geometry +0+0 -composite -depth 8 -strip "$2"
}
tile Papyrus.icon/Assets/pages.png papyrus.png
tile small.png "$work/small.png"
set_dir="$work/Papyrus.iconset"
mkdir "$set_dir"
for n in 16 32 128 256 512; do
  for scale in 1 2; do
    px=$((n * scale)) name="icon_${n}x${n}" from=papyrus.png
    [ "$scale" = 2 ] && name="$name@2x"
    [ "$px" -le 64 ] && from="$work/small.png"
    magick "$from" -resize "${px}x${px}" "$set_dir/$name.png"
  done
done
iconutil -c icns "$set_dir" -o Papyrus.icns
echo "built Assets.car, Papyrus.icns, papyrus.png and the iOS icon.png"
