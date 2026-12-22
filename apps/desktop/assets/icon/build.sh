#!/bin/sh
# Builds the icons from papyrus.svg, which is pixel art on a 32 by 32 grid:
#   Papyrus.icns, papyrus.png   macOS: a rounded tile with a shadow (1024 px)
#   ../../ios/icon.png          iOS: to the edges and opaque; iOS rounds it (1024 px)
# Needs rsvg-convert and ImageMagick (brew install librsvg imagemagick); iconutil is macOS's own.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rsvg-convert -w 1024 -h 1024 papyrus.svg -o "$work/full.png"
magick "$work/full.png" -alpha off -strip ../../ios/icon.png
# The tile is 832 px, so that each pixel of the drawing is exactly 26.
rsvg-convert -w 832 -h 832 papyrus.svg -o "$work/art.png"
magick -size 832x832 xc:black -fill white -draw "roundrectangle 0,0 831,831 187,187" "$work/mask.png"
magick "$work/art.png" "$work/mask.png" -alpha off -compose CopyOpacity -composite "$work/tile.png"
magick -size 1024x1024 xc:none \
  \( "$work/tile.png" -background black -shadow 30x14+0+0 \) -gravity center -geometry +0+10 -compose over -composite \
  "$work/tile.png" -gravity center -geometry +0+0 -composite -depth 8 -strip papyrus.png
set_dir="$work/Papyrus.iconset"
mkdir "$set_dir"
for n in 16 32 128 256 512; do
  for scale in 1 2; do
    px=$((n * scale)) name="icon_${n}x${n}"
    [ "$scale" = 2 ] && name="$name@2x"
    magick papyrus.png -filter Box -resize "${px}x${px}" "$set_dir/$name.png"
  done
done
iconutil -c icns "$set_dir" -o Papyrus.icns
echo "built Papyrus.icns, papyrus.png and the iOS icon.png"
