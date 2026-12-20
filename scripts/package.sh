#!/bin/zsh
# Build Prozess.app and package it for release: dist/Prozess-macOS-arm64.{dmg,zip} + SHA256SUMS.txt
set -euo pipefail
cd "${0:A:h}/.."

./scripts/bundle.sh
APP="$HOME/Applications/Prozess.app"
VERSION=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$APP/Contents/Info.plist")
NAME="Prozess-macOS-arm64"

rm -rf dist && mkdir -p dist/stage
ditto "$APP" dist/stage/Prozess.app
ln -s /Applications dist/stage/Applications
hdiutil create -quiet -volname "Prozess $VERSION" -srcfolder dist/stage -ov -format UDZO -fs HFS+ "dist/$NAME.dmg"
ditto -c -k --sequesterRsrc --keepParent "$APP" "dist/$NAME.zip"
rm -rf dist/stage
(cd dist && shasum -a 256 "$NAME.dmg" "$NAME.zip" > SHA256SUMS.txt)
echo "Packaged Prozess $VERSION:"; ls -lh dist
