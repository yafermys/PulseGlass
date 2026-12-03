#!/usr/bin/env bash
set -euo pipefail

BIN_SRC="${1:-./target/release/babbs}"
if [ ! -f "$BIN_SRC" ] && [ -f "./babbs" ]; then
    BIN_SRC="./babbs"
fi
if [ ! -f "$BIN_SRC" ]; then
    echo "Binary not found at $BIN_SRC. Build first with: cargo build --release --bin babbs"
    exit 1
fi

"$BIN_SRC" --install
echo "babbs installed to ~/.local/bin/babbs and added to your desktop application menu."
