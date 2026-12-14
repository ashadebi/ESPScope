#!/usr/bin/env bash
# Pasang binary spd-monitor + launcher ke menu aplikasi user (tanpa sudo)
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
install -m 755 spd-monitor "$HOME/.local/bin/spd-monitor"
sed "s|/home/ashadebi|$HOME|" spd-monitor.desktop > "$HOME/.local/share/applications/spd-monitor.desktop"
echo "terpasang: $HOME/.local/bin/spd-monitor"
echo "jalanin: spd-monitor   (atau dari menu aplikasi: SPD Monitor)"
