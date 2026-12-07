#!/usr/bin/env bash
# Build the release app and make it the system's "Photo Archive Syncer":
#   ~/.local/bin/photo-archive-syncer   symlink to the release binary (so every build updates it)
#   ~/.local/share/applications/…desktop   launcher entry with the icon
# Run after every change you want in the stable app:  npm run install:local
# It shares its data (library database, settings) with `tauri dev`, so do not run both at the same time.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
BIN="$ROOT/src-tauri/target/release/photo-archive-syncer"

if [ "${1:-}" != "--link-only" ]; then
  npm run tauri build -- --no-bundle
fi
[ -x "$BIN" ] || { echo "No release binary at $BIN (run without --link-only first)" >&2; exit 1; }

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/512x512/apps"
ln -sfn "$BIN" "$HOME/.local/bin/photo-archive-syncer"
cp "$ROOT/src-tauri/icons/icon.png" "$HOME/.local/share/icons/hicolor/512x512/apps/photo-archive-syncer.png"
cat > "$HOME/.local/share/applications/photo-archive-syncer.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Photo Archive Syncer
Comment=Local-first photo and video archive
Exec=$HOME/.local/bin/photo-archive-syncer
Icon=photo-archive-syncer
Terminal=false
Categories=Graphics;Photography;
StartupWMClass=photo-archive-syncer
DESK
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

echo "Installed: $HOME/.local/bin/photo-archive-syncer -> $BIN"
git -C "$ROOT" log -1 --format='Commit: %h %s' 2>/dev/null || true
