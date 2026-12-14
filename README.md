# ESPScope — SPD Monitor + Designer Otomatis (ESP32-S3)

Monitor cartridge SPD (Schneider Acti9 iPRD1 dkk) lewat kontak kering
COM/NO/NC + modul PC817 2 channel, dengan dashboard web, webhook,
layout LCD ala PanelForge/MicroGUI, provisioning WiFi via USB, dan
**GUI desktop native Linux** yang juga bisa mendesain alat ESP32 lain
secara otomatis (katalog board/sensor/relay/power → wiring otomatis).

📖 **Panduan lengkap: [PANDUAN.md](PANDUAN.md)**

## Fitur

- Status SPD: **SEHAT / RUSAK / PUTUS / ERROR_WIRING** dari kontak NO+NC
- Isolasi optik penuh: sisi lapangan supply terpisah, GND tidak digabung
- Dashboard web + API JSON + webhook saat status berubah + OTA `/update`
- LCD SPI 320×240 opsional (ILI9341/ST7789) + touch CST816,
  layout dari editor PanelForge via `POST /layout`
- Provisioning WiFi via USB serial (PING/SCAN/WIFI), AP bawaan, atau web
- GUI native Linux (Rust + egui): monitor, **desain otomatis**
  (~35 komponen, 8 board, 10 modul power, auto-assign pin anti-bentrok,
  diagram wiring, estimasi arus, ekspor wiring.md + sketch .ino),
  provisioning, flash, serial monitor

## Cepat mulai

```bash
# izin port serial (sekali saja)
sudo usermod -aG dialout $USER   # lalu login ulang

# firmware
python3 -m venv .venv && .venv/bin/pip install platformio
.venv/bin/pio run -e esp32-s3-n8r2 -t upload
# varian LCD: esp32-s3-n8r2-lcd-ili9341 / esp32-s3-n8r2-lcd-st7789

# GUI desktop
cd desktop && cargo build --release && ./install-kandang.sh
spd-monitor
```

Wiring inti: OUT1 modul 817 → GPIO18 (NO), OUT2 → GPIO17 (NC),
VCC modul → 3V3. Sisi lapangan: cabut jumper kuning, +5V terpisah → COM,
NO → IN1, NC → IN2, G1/G2 → GND_iso. Detail di [PANDUAN.md](PANDUAN.md).

## Lisensi

MIT
