#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PLUGIN_ID="io.github.polygonprincess.corsairvirtuoso"
BIN_NAME="corsair-virtuoso-status"
PLASMOID_DIR="$REPO_DIR/plasmoid"
STAGED_BIN="$PLASMOID_DIR/contents/bin/$BIN_NAME"
UDEV_SRC="$REPO_DIR/udev/70-corsair-virtuoso-xt.rules"
UDEV_DEST="/etc/udev/rules.d/70-corsair-virtuoso-xt.rules"
OLD_UDEV="/etc/udev/rules.d/99-corsair-virtuoso-xt.rules"

INSTALL_UDEV=false
for arg in "$@"; do
    case "$arg" in
        --install-udev)
            INSTALL_UDEV=true
            ;;
        -h|--help)
            echo "Usage: $0 [--install-udev]"
            exit 0
            ;;
        *)
            echo "Error: unknown argument: $arg" >&2
            echo "Usage: $0 [--install-udev]" >&2
            exit 2
            ;;
    esac
done

echo "==> Building release binary..."
cargo build --release --manifest-path "$REPO_DIR/Cargo.toml"

echo "==> Staging binary into $STAGED_BIN..."
install -Dm755 "$REPO_DIR/target/release/$BIN_NAME" "$STAGED_BIN"

echo "==> Installing/upgrading Plasma 6 plasmoid ($PLUGIN_ID)..."
UPGRADED=false
if kpackagetool6 --type Plasma/Applet --show "$PLUGIN_ID" >/dev/null 2>&1; then
    kpackagetool6 --type Plasma/Applet --upgrade "$PLASMOID_DIR"
    UPGRADED=true
else
    kpackagetool6 --type Plasma/Applet --install "$PLASMOID_DIR"
fi

if $INSTALL_UDEV; then
    echo "==> Installing udev rule to $UDEV_DEST..."
    sudo install -Dm644 "$UDEV_SRC" "$UDEV_DEST"
    if [[ -e "$OLD_UDEV" ]]; then
        echo "==> Removing stale $OLD_UDEV..."
        sudo rm -f "$OLD_UDEV"
    fi
    sudo udevadm control --reload-rules
    sudo udevadm trigger --subsystem-match=hidraw
else
    if ! cmp -s "$UDEV_SRC" "$UDEV_DEST" 2>/dev/null || [[ -e "$OLD_UDEV" ]]; then
        echo ""
        echo "NOTE: udev rule $UDEV_DEST is not installed/up-to-date (or stale $OLD_UDEV exists)."
        echo "Run the following to grant uaccess to 1b1c:0a62, 1b1c:0a63, and 1b1c:0a64:"
        echo "  ./scripts/install.sh --install-udev"
    fi
fi

if $UPGRADED; then
    echo ""
    echo "NOTE: Plasmoid upgraded. Restart Plasma to reload QML changes:"
    echo "  systemctl --user restart plasma-plasmashell.service"
fi

echo "==> Done."