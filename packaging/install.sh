#!/usr/bin/env bash
# Branch'i derleyip kurar. Varsayılan önek: ~/.local (root gerekmez).
#   ./packaging/install.sh            → ~/.local
#   sudo PREFIX=/usr/local ./packaging/install.sh
#   ./packaging/install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")/.."
PREFIX="${PREFIX:-$HOME/.local}"
APP=com.ensignsoft.Branch

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$PREFIX/bin/branch" "$PREFIX/share/applications/$APP.desktop" "$PREFIX/share/metainfo/$APP.metainfo.xml"
  find "$PREFIX/share/icons/hicolor" -name "$APP*" -delete 2>/dev/null || true
  echo "Kaldırıldı: $PREFIX"
  exit 0
fi

# Eski geliştirme kurulumlarından kalan, depo içindeki ikiliyi/simgeyi
# gösteren masaüstü girdileri sistem girdisini gölgeler (simge görünmez).
for stale in "$HOME/.local/share/applications/$APP.desktop"; do
  if [[ -f "$stale" && "$stale" != "$PREFIX/share/applications/$APP.desktop" ]] && grep -q "target/release/branch\|crates/branch/data" "$stale"; then
    mv "$stale" "$stale.eski" && echo "Eski masaüstü girdisi devre dışı: $stale.eski"
  fi
done

cargo build --release --locked
install -Dm755 target/release/branch "$PREFIX/bin/branch"
install -Dm644 "packaging/$APP.desktop" "$PREFIX/share/applications/$APP.desktop"
install -Dm644 "packaging/$APP.metainfo.xml" "$PREFIX/share/metainfo/$APP.metainfo.xml"
(cd data/icons && find hicolor -type f -name "$APP*" -exec install -Dm644 {} "$PREFIX/share/icons/{}" \;)
gtk-update-icon-cache -qtf "$PREFIX/share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$PREFIX/share/applications" 2>/dev/null || true
echo "Kuruldu: $PREFIX/bin/branch"
