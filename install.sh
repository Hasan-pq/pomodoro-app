#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$HOME/.local/bin"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"
APPS_DIR="$HOME/.local/share/applications"
DESKTOP_DIR="$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")"
DESKTOP_FILE="$APPS_DIR/pomodoro.desktop"

cd "$ROOT"
cargo build --release

install -Dm755 target/release/my-app "$APP_DIR/pomodoro"
install -Dm644 assets/pomodoro.svg "$ICON_DIR/pomodoro.svg"

cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=Pomodoro
GenericName=Focus Timer
GenericName[tr]=Odak Zamanlayıcısı
Comment=Simple pomodoro focus timer
Comment[tr]=Basit pomodoro odaklanma zamanlayıcısı
Exec=$APP_DIR/pomodoro
Icon=pomodoro
Terminal=false
Categories=Utility;
Keywords=focus;timer;break;odak;zamanlayıcı;mola;
StartupNotify=true
StartupWMClass=pomodoro
SingleMainWindow=true
X-GNOME-UsesNotifications=true
EOF
chmod 644 "$DESKTOP_FILE"

mkdir -p "$DESKTOP_DIR"
install -m755 "$DESKTOP_FILE" "$DESKTOP_DIR/Pomodoro.desktop"

# Masaüstü kısayolunu güvenilir olarak işaretle (destekleyen ortamlarda)
gio set "$DESKTOP_DIR/Pomodoro.desktop" metadata::trusted true >/dev/null 2>&1 || true

update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 >/dev/null 2>&1 || true
fi

echo "Kuruldu:"
echo " - Uygulama:  $APP_DIR/pomodoro"
echo " - Menü:      $DESKTOP_FILE"
echo " - Masaüstü:  $DESKTOP_DIR/Pomodoro.desktop"
