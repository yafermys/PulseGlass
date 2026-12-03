#!/usr/bin/env bash
set -euo pipefail

if [ -x "$HOME/.local/bin/babbs" ]; then
    "$HOME/.local/bin/babbs" --uninstall
else
    rm -f "$HOME/.local/bin/babbs" \
          "$HOME/.local/share/applications/babbs.desktop" \
          "$HOME/.local/share/icons/hicolor/256x256/apps/babbs.png" \
          "$HOME/.config/autostart/babbs.desktop" \
          "$HOME/.local/bin/pulseglass" \
          "$HOME/.local/share/applications/pulseglass.desktop" \
          "$HOME/.local/share/icons/hicolor/256x256/apps/pulseglass.png" \
          "$HOME/.config/autostart/pulseglass.desktop"
    echo "babbs removed."
fi
