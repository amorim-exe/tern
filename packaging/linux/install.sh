#!/bin/sh
# Install tern from the release tarball.
#   ./install.sh            -> ~/.local (no root needed)
#   sudo ./install.sh --system -> /usr/local
#   ./install.sh --uninstall [--system]
set -eu
cd "$(dirname "$0")"

PREFIX="${HOME}/.local"
UNINSTALL=0
for a in "$@"; do
    case "$a" in
        --system) PREFIX=/usr/local ;;
        --prefix=*) PREFIX="${a#--prefix=}" ;;
        --uninstall) UNINSTALL=1 ;;
        -h|--help) sed -n '2,5p' "$0"; exit 0 ;;
        *) echo "unknown option: $a" >&2; exit 1 ;;
    esac
done

BIN="$PREFIX/bin"
APPS="$PREFIX/share/applications"
ICONS="$PREFIX/share/icons/hicolor"

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$APPS" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$ICONS" 2>/dev/null || true
}

if [ "$UNINSTALL" = 1 ]; then
    rm -f "$BIN/tern" "$APPS/tern.desktop"
    for d in "$ICONS"/*/apps/tern.png; do rm -f "$d"; done
    refresh
    echo "tern removed from $PREFIX (your config in ~/.config/tern is kept)"
    exit 0
fi

install -Dm755 tern "$BIN/tern"
install -Dm644 tern.desktop "$APPS/tern.desktop"
for s in icons/*/; do
    size=$(basename "$s")
    install -Dm644 "$s/tern.png" "$ICONS/$size/apps/tern.png"
done
# Point the launcher at the installed binary (~/.local/bin may not be on PATH).
sed -i "s|^Exec=tern|Exec=$BIN/tern|" "$APPS/tern.desktop"
refresh

echo "tern installed to $BIN/tern"
case ":$PATH:" in
    *":$BIN:"*) ;;
    *) echo "note: $BIN is not on your PATH; add it to run 'tern' from a shell" ;;
esac
