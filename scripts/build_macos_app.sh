#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
WEB_DIR="$ROOT_DIR/apps/desktop/web"
TAURI_DIR="$ROOT_DIR/apps/desktop/src-tauri"
ICON_SRC="$TAURI_DIR/icons/icon_1024.png"
APP_OUT="$ROOT_DIR/LMDoc.app"

echo "==> 1. Generating Tauri PNGs & macOS AppIcon.icns from $ICON_SRC"
ICONSET_DIR="/tmp/lmdoc_appicon.iconset"
rm -rf "$ICONSET_DIR"
mkdir -p "$ICONSET_DIR"

sips -s format png -z 16 16     "$ICON_SRC" --out "$ICONSET_DIR/16.png"   >/dev/null
sips -s format png -z 32 32     "$ICON_SRC" --out "$ICONSET_DIR/32.png"   >/dev/null
sips -s format png -z 64 64     "$ICON_SRC" --out "$ICONSET_DIR/64.png"   >/dev/null
sips -s format png -z 128 128   "$ICON_SRC" --out "$ICONSET_DIR/128.png"  >/dev/null
sips -s format png -z 256 256   "$ICON_SRC" --out "$ICONSET_DIR/256.png"  >/dev/null
sips -s format png -z 512 512   "$ICON_SRC" --out "$ICONSET_DIR/512.png"  >/dev/null
sips -s format png -z 1024 1024 "$ICON_SRC" --out "$ICONSET_DIR/1024.png" >/dev/null

python3 - "$ICONSET_DIR" "$TAURI_DIR/icons/AppIcon.icns" << 'PY'
import pathlib, struct, sys

src_dir = pathlib.Path(sys.argv[1])
out_path = pathlib.Path(sys.argv[2])
entries = [
    (b"icp4", "16.png"),
    (b"ic11", "32.png"),
    (b"icp5", "32.png"),
    (b"ic12", "64.png"),
    (b"icp6", "64.png"),
    (b"ic07", "128.png"),
    (b"ic13", "256.png"),
    (b"ic08", "256.png"),
    (b"ic14", "512.png"),
    (b"ic09", "512.png"),
    (b"ic10", "1024.png"),
]
chunks = []
for ostype, name in entries:
    data = (src_dir / name).read_bytes()
    chunks.append(struct.pack(">4sI", ostype, 8 + len(data)) + data)
body = b"".join(chunks)
out_path.write_bytes(struct.pack(">4sI", b"icns", 8 + len(body)) + body)
PY

cp "$ICONSET_DIR/32.png"  "$TAURI_DIR/icons/32x32.png"
cp "$ICONSET_DIR/128.png" "$TAURI_DIR/icons/128x128.png"
cp "$ICONSET_DIR/512.png" "$TAURI_DIR/icons/icon.png"
rm -rf "$ICONSET_DIR"

echo "==> 2. Testing & building web frontend"
cd "$WEB_DIR"
npm test
npm run build

echo "==> 3. Running clippy & building Tauri Release binary (offline)"
cd "$TAURI_DIR"
cargo clippy --offline --all-targets -- -D warnings
cargo build --release --offline

echo "==> 4. Building native macOS WebKit PDF helper"
HELPER_BIN="$TAURI_DIR/target/release/lmdoc-html2pdf"
swiftc -O -framework AppKit -framework WebKit "$ROOT_DIR/scripts/macos_html2pdf.swift" -o "$HELPER_BIN"

echo "==> 5. Assembling standalone macOS app bundle: $APP_OUT"
rm -rf "$APP_OUT"
mkdir -p "$APP_OUT/Contents/MacOS" "$APP_OUT/Contents/Resources"

cp "$TAURI_DIR/target/release/lmdoc-desktop" "$APP_OUT/Contents/MacOS/LMDoc"
cp "$HELPER_BIN" "$APP_OUT/Contents/MacOS/lmdoc-html2pdf"
chmod +x "$APP_OUT/Contents/MacOS/LMDoc" "$APP_OUT/Contents/MacOS/lmdoc-html2pdf"
cp "$TAURI_DIR/icons/AppIcon.icns" "$APP_OUT/Contents/Resources/AppIcon.icns"

cat > "$APP_OUT/Contents/Info.plist" << 'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>zh_CN</string>
  <key>CFBundleDisplayName</key>
  <string>LMDoc</string>
  <key>CFBundleExecutable</key>
  <string>LMDoc</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>com.lmdoc.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>LMDoc</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>md</string>
        <string>markdown</string>
        <string>lmdoc</string>
      </array>
      <key>CFBundleTypeName</key>
      <string>Markdown / LMDoc Document</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
    </dict>
  </array>
</dict>
</plist>
PLIST

echo "==> 5. Ad-hoc signing LMDoc.app"
codesign --force --deep --sign - "$APP_OUT"

echo "==> Done! Standalone macOS app ready at: $APP_OUT"
ls -lh "$APP_OUT/Contents/MacOS/LMDoc" "$APP_OUT/Contents/Resources/AppIcon.icns"
