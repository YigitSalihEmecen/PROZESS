#!/bin/zsh
# Build, bundle and sign Prozess.app with a stable local identity, so macOS keeps the
# microphone permission across rebuilds (TCC keys on the signing certificate, not the binary hash).
set -euo pipefail
cd "${0:A:h}/.."

APP="$HOME/Applications/Prozess.app"
ID="Prozess Local Signing"
KC="$HOME/Library/Keychains/prozess-signing.keychain-db"
KCPASS="prozess-local"
cargo build --release -p prozess
META=$(cargo metadata --format-version 1 --no-deps)
TARGET=$(print -r -- "$META" | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
VERSION=$(print -r -- "$META" | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="prozess"))')

if ! security find-certificate -c "$ID" "$KC" >/dev/null 2>&1; then
  echo "Creating local code-signing identity in $KC"
  tmp=$(mktemp -d)
  cat > "$tmp/cfg" <<EOF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $ID
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout "$tmp/key.pem" -out "$tmp/cert.pem" -config "$tmp/cfg" 2>/dev/null
  openssl pkcs12 -export -inkey "$tmp/key.pem" -in "$tmp/cert.pem" -out "$tmp/id.p12" -passout pass:prozess -name "$ID"
  security create-keychain -p "$KCPASS" "$KC" 2>/dev/null || true
  security set-keychain-settings "$KC"
  security unlock-keychain -p "$KCPASS" "$KC"
  security import "$tmp/id.p12" -k "$KC" -P prozess -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KCPASS" "$KC" >/dev/null
  rm -rf "$tmp"
fi
security unlock-keychain -p "$KCPASS" "$KC"

rm -rf "$APP"; mkdir -p "$HOME/Applications"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET/release/prozess" "$APP/Contents/MacOS/Prozess"
[[ -f assets/Prozess.icns ]] && cp assets/Prozess.icns "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Prozess</string>
  <key>CFBundleDisplayName</key><string>Prozess</string>
  <key>CFBundleIdentifier</key><string>gg.prozess.app</string>
  <key>CFBundleExecutable</key><string>Prozess</string>
  <key>CFBundleIconFile</key><string>Prozess</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Prozess processes your guitar from your audio interface in real time.</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
</dict></plist>
EOF
cat > "$TARGET/entitlements.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.device.audio-input</key><true/>
</dict></plist>
EOF
xattr -cr "$APP"
if security find-identity -v -p codesigning "$KC" | grep -q "$ID"; then
  codesign --force --options runtime --entitlements "$TARGET/entitlements.plist" --keychain "$KC" -s "$ID" "$APP"
else
  # ponytail: identity not trusted yet; ad-hoc sign with a fixed designated requirement so the
  # mic grant survives rebuilds. Trust the cert once (see README) to switch to the real identity.
  codesign --force --options runtime --entitlements "$TARGET/entitlements.plist" -s - \
    -r='designated => identifier "gg.prozess.app"' "$APP"
fi
xattr -cr "$APP" 2>/dev/null || true
codesign --verify --strict "$APP" && echo "Signed: $(codesign -dr - "$APP" 2>&1 | tail -1)"
