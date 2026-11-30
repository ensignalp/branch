#!/usr/bin/env bash
# Branch'i yalıtılmış başsız GNOME Shell (Wayland) içinde çalıştırıp her
# sayfanın ekran görüntüsünü alır. Çalışan oturuma dokunmaz; gerçek kare
# saati olduğu için animasyonlar ve geçişler tamamlanır (Broadway'den farkı).
# Kullanım: tools/shell-shot.sh <config.toml> <çıktı-dizini> [sayfalar...]
#   BRANCH_SHOT_EXTRA=prefs|rail ortam değişkeni de iletilir.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cfg="$1"; out="$2"; shift 2
pages=("${@:-changes}")
tmp="$(mktemp -d /tmp/branch-shell.XXXXXX)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp"/{data,config/branch,config/glib-2.0/settings,cache,runtime,state} "$out"
chmod 700 "$tmp/runtime"
cp "$cfg" "$tmp/config/branch/config.toml"
[[ -d "$HOME/.local/share/fonts" ]] && ln -s "$HOME/.local/share/fonts" "$tmp/data/fonts"
cat > "$tmp/config/glib-2.0/settings/keyfile" <<KF
[org/gnome/shell]
welcome-dialog-last-shown-version='999'
KF
bin="$here/target/release/branch"
env XDG_DATA_HOME="$tmp/data" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache" \
    XDG_RUNTIME_DIR="$tmp/runtime" XDG_STATE_HOME="$tmp/state" GSETTINGS_BACKEND=keyfile \
    XDG_CURRENT_DESKTOP=GNOME BIN="$bin" OUT="$out" PAGES="${pages[*]}" EXTRA="${BRANCH_SHOT_EXTRA:-none}" \
    dbus-run-session -- bash -c '
      gnome-shell --headless --virtual-monitor 1280x820 --wayland --no-x11 >"$XDG_CACHE_HOME/shell.log" 2>&1 &
      shell=$!
      for i in $(seq 1 50); do [[ -S "$XDG_RUNTIME_DIR/wayland-0" ]] && break; sleep 0.2; done
      sleep 1
      for p in $PAGES; do
        mkdir -p "$OUT/$p"
        WAYLAND_DISPLAY=wayland-0 GDK_BACKEND=wayland BRANCH_START_PAGE=$p BRANCH_SHOT_EXTRA=$EXTRA \
          BRANCH_SNAPSHOT_DIR="$OUT/$p" timeout 60 "$BIN" >/dev/null 2>&1 || true
      done
      kill $shell 2>/dev/null || true
    '
ls -R "$out" | head -40
