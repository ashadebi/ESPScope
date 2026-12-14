# ESPScope — ESP32 Design, Provisioning & Monitoring Toolkit

ESPScope is a general-purpose toolkit for building ESP32 projects:
a native Linux desktop GUI with an automatic hardware designer, USB WiFi
provisioning, firmware flashing, and a serial monitor — plus a reference
ESP32-S3 firmware with a web dashboard, OTA updates, and optional LCD
layout support.

📖 **Full guide: [GUIDE.md](GUIDE.md)**

## Features

- **Automatic designer** — catalog of 8 ESP32 boards (S3 N8R2/N16R8/N8R8,
  S3 touch display, CYD, classic DevKit, C3, C6), ~35 components
  (relays, ultrasonic, temperature/humidity, I2C sensors, displays,
  RS485, GSM, Ethernet, storage, and more), and 10 power modules.
  Pins are auto-assigned without conflicts: shared I2C/SPI buses,
  analog inputs forced to ADC1, USB/strapping/flash pins avoided.
  Live wiring diagram, per-component wiring table and safety notes,
  current budget vs. power module, and export of `wiring.md`,
  an Arduino sketch, and `design.json`.
- **Web server options matched to the board** — dashboard, OTA, and LCD
  layout features are checked against flash/PSRAM size automatically.
- **USB WiFi provisioning** — detect the board over USB, scan WiFi
  networks from the ESP32 itself, pick an SSID, send the password over
  serial. Stored in NVS, connects immediately. No captive portal needed.
- **Reference firmware (ESP32-S3)** — web dashboard + JSON API + webhook,
  OTA update page, optional SPI LCD (ILI9341/ST7789) with touch and
  drag-and-drop style layouts received over HTTP.
- **Native Linux GUI** (Rust + egui, no Electron): monitor, designer,
  provisioning, flash, and serial monitor in one window.

## Quick start

```bash
# serial port permission (once)
sudo usermod -aG dialout $USER   # then log in again

# firmware
python3 -m venv .venv && .venv/bin/pip install platformio
.venv/bin/pio run -e esp32-s3-n8r2 -t upload
# LCD variants: esp32-s3-n8r2-lcd-ili9341 / esp32-s3-n8r2-lcd-st7789

# desktop GUI
cd desktop && cargo build --release && ./install-kandang.sh
espscope
```

## License

MIT
