#!/usr/bin/env bash
# Per-user install of iwdtray, for trying it out without a package.
#
#   scripts/install-user.sh            build, install, start at login
#   scripts/install-user.sh uninstall  undo everything this script did
#
# Binaries go to ~/.local/lib/iwdtray, which is deliberately not on PATH.
set -euo pipefail

prefix="$HOME/.local/lib/iwdtray"
autostart="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
tray_entry="$autostart/iwdtray.desktop"
# Versions before 0.1.2 hid iwgtk's autostart entry with this file.
iwgtk_override="$autostart/iwgtk-indicator.desktop"

# Removes that file, but only if one of those versions wrote it.
remove_iwgtk_override() {
    if [[ -f "$iwgtk_override" ]] && grep -qx "X-iwdtray-override=true" "$iwgtk_override"; then
        rm -f "$iwgtk_override"
        echo "iwgtk will autostart again from the next login."
    fi
}

uninstall() {
    rm -f "$tray_entry"
    rm -rf "$prefix"
    remove_iwgtk_override
    echo "Removed."
}

do_install() {
    local root
    root="$(cd "$(dirname "$0")/.." && pwd)"
    cargo build --release --locked --manifest-path "$root/Cargo.toml"

    install -Dm755 "$root/target/release/iwdtray" "$prefix/iwdtray"
    install -Dm755 "$root/target/release/iwdtray-gui" "$prefix/iwdtray-gui"

    # The packaged autostart entry, pointed at this install.
    mkdir -p "$autostart"
    sed "s|^Exec=.*|Exec=\"$prefix/iwdtray\"|" "$root/data/iwdtray.desktop" > "$tray_entry"

    remove_iwgtk_override
    echo "Installed to $prefix; iwdtray starts at login."
}

case "${1:-install}" in
    install) do_install ;;
    uninstall) uninstall ;;
    *) echo "usage: $0 [install|uninstall]" >&2; exit 2 ;;
esac
