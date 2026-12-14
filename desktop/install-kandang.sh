#!/usr/bin/env bash
# Pasang binary espscope + launcher ke menu aplikasi user (tanpa sudo)
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
install -m 755 espscope "$HOME/.local/bin/espscope"
sed "s|/home/ashadebi|$HOME|" espscope.desktop > "$HOME/.local/share/applications/espscope.desktop"
echo "terpasang: $HOME/.local/bin/espscope"
echo "jalanin: espscope   (atau dari menu aplikasi: ESPScope)"
