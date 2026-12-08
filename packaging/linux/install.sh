#!/bin/sh
# Install myterm from the release tarball.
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
    rm -f "$BIN/myterm" "$APPS/myterm.desktop"
    for d in "$ICONS"/*/apps/myterm.png; do rm -f "$d"; done
    refresh
    echo "myterm removed from $PREFIX (your config in ~/.config/myterm is kept)"
    exit 0
fi

install -Dm755 myterm "$BIN/myterm"
install -Dm644 myterm.desktop "$APPS/myterm.desktop"
for s in icons/*/; do
    size=$(basename "$s")
    install -Dm644 "$s/myterm.png" "$ICONS/$size/apps/myterm.png"
done
# Point the launcher at the installed binary (~/.local/bin may not be on PATH).
sed -i "s|^Exec=myterm|Exec=$BIN/myterm|" "$APPS/myterm.desktop"
refresh

echo "myterm installed to $BIN/myterm"
case ":$PATH:" in
    *":$BIN:"*) ;;
    *) echo "note: $BIN is not on your PATH; add it to run 'myterm' from a shell" ;;
esac
