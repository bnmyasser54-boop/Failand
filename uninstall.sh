#!/usr/bin/env bash
set -euo pipefail

echo "==> Menghentikan proses Failand yang sedang berjalan..."
pkill -x failand 2>/dev/null || true

echo "==> Menghapus instalasi Failand dari ~/.local..."
rm -f "$HOME/.local/bin/failand"
rm -f "$HOME/.local/share/applications/failand.desktop"
rm -f "$HOME/.local/share/icons/hicolor/scalable/apps/failand.svg"
rm -f "$HOME/.config/autostart/failand.desktop"

GNOME_EXT_UUID="failand-window-watcher@failand.id"
if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions disable "$GNOME_EXT_UUID" 2>/dev/null || true
fi
rm -rf "$HOME/.local/share/gnome-shell/extensions/$GNOME_EXT_UUID"

echo "==> Failand berhasil dihapus dari sistem pengguna."
