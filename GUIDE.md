# ESPScope Guide

Complete walkthrough: design a project automatically, wire it, flash it,
provision WiFi over USB, and monitor it from the desktop GUI or the web.

## 1. Overview

```
   Sensors / relays / displays / modules
                  │
             ESP32 board  ── WiFi ──  Web dashboard + webhook
                  │ USB
        ESPScope desktop GUI (Linux, native)
        designer · provisioning · flash · serial monitor
```

ESPScope has three parts:

1. **Desktop GUI** (`desktop/`, Rust + egui) — design, provision, flash.
2. **Reference firmware** (`src/main.cpp`, PlatformIO) — ESP32-S3 with web
   dashboard, JSON API, webhook, OTA, optional LCD layouts, and a serial
   provisioning protocol.
3. **Designer exports** — wiring guide, Arduino sketch, and design JSON
   generated from your component selection.

## 2. Automatic designer

Open the **Automatic Design** tab:

1. **Pick a board** — ESP32-S3 N8R2/N16R8/N8R8, S3 touch display, CYD,
   classic DevKit, C3, or C6. Flash, PSRAM, WiFi, and reserved pins are
   shown and respected automatically.
2. **Add components** from the catalog (~35): relays (1/2/4 channel),
   solid-state relay, ultrasonic HC-SR04, DHT11/22, DS18B20, I2C sensors
   (BME280, SHT31, MPU6050, BH1750, INA219), energy metering, GPS,
   analog sensors (soil, LDR, gas, current, rain), RFID, TFT/OLED/7-segment
   displays, RS485, GSM, microSD, RTC, Ethernet, and more.
3. **Pick a power module** — USB, AMS1117, MP1584, LM2596, XL4015,
   TP4056 + 18650, 18650 UPS, isolated 5V supply, 12V DIN-rail PSU + buck,
   or PoE splitter.
4. **Pins are auto-assigned** without conflicts:
   - I2C and SPI devices share their bus, each SPI device gets its own CS
   - analog inputs are forced to ADC1 pins (ADC2 conflicts with WiFi)
   - USB, strapping, flash/PSRAM, and input-only pins are avoided
   - a live wiring diagram, wiring table, and per-component safety notes
     (level shifting, separate coil/servo supplies, pull-ups) are shown
5. **Current budget** is estimated and compared with the power module;
   undersized supplies are flagged.
6. **Web server options** (dashboard, OTA, LCD layout) are validated
   against the board's flash/PSRAM — e.g. 4MB flash means a tight OTA
   partition, no PSRAM means smaller LCD layouts.
7. **Export** writes to `design/`:
   - `wiring.md` — complete wiring guide for your selection
   - `designer.ino` — Arduino sketch with pin defines, component init,
     WiFi + serial provisioning, and web server if selected
   - `design.json` — machine-readable design summary

## 3. Linux setup (once)

Your user needs serial port access:

```bash
sudo usermod -aG dialout $USER
# log in again, or for immediate access without logging out:
sudo chmod 666 /dev/ttyACM0
```

Permanent alternative (udev rule for Espressif USB, vendor 303a):

```bash
echo 'SUBSYSTEM=="tty", ATTRS{idVendor}=="303a", MODE="0666"' | sudo tee /etc/udev/rules.d/99-esp32.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Install PlatformIO in the project venv:

```bash
cd ESPScope
python3 -m venv .venv
.venv/bin/pip install platformio
```

## 4. Flashing firmware

Connect the board over USB and confirm it enumerates:

```bash
lsusb | grep -i espressif     # 303a:xxxx
ls -l /dev/ttyACM*
```

Pick a firmware variant:

```bash
# no LCD
.venv/bin/pio run -e esp32-s3-n8r2 -t upload

# SPI LCD ILI9341 + HTTP layouts
.venv/bin/pio run -e esp32-s3-n8r2-lcd-ili9341 -t upload

# SPI LCD ST7789 + HTTP layouts
.venv/bin/pio run -e esp32-s3-n8r2-lcd-st7789 -t upload
```

Board settings are locked in `platformio.ini`: 8MB flash, QSPI PSRAM
(N8R2 is not OPI), USB CDC on boot, `default_8MB` partitions.

If upload cannot enter download mode: hold **BOOT**, tap **RST/EN**,
release BOOT, retry. The port disappearing/reappearing after upload is
normal USB CDC behavior.

Serial monitor:

```bash
.venv/bin/pio device monitor
```

### Optional LCD wiring (SPI 320×240)

| LCD | ESP32-S3 |
|---|---|
| MOSI | GPIO11 |
| SCK | GPIO12 |
| MISO | GPIO13 |
| CS | GPIO10 |
| DC | GPIO14 |
| RST | GPIO21 |
| BL | GPIO48 |
| Touch (CST816) SDA/SCL | GPIO8 / GPIO9 |

Note: GPIO19/20 on ESP32-S3 are the native USB lines — never use them
for signals while USB CDC is enabled.

## 5. WiFi provisioning (3 ways)

### A. Desktop GUI over USB (recommended)

1. Open the GUI, **Provisioning WiFi** tab.
2. **Detect board (PING)** — the board replies with chip, flash, PSRAM,
   MAC, and status.
3. **Scan WiFi from the ESP32** — SSID list with RSSI, click to select.
4. Enter the password → **Send SSID+password over USB**. Stored in NVS,
   the board connects immediately and replies with its IP.

### B. Built-in access point

After flashing, the board opens an open AP. Join it, open
`http://192.168.4.1/`, and use the settings page (device name, SSID,
password, optional webhook), save, and it restarts onto your network.

### C. Serial protocol (115200 baud, line based)

```
PING                      -> PONG {json board info}
SCAN                      -> AP list (SSID, RSSI, encryption)
WIFI<TAB>ssid<TAB>pass    -> WIFI_SAVED, then WIFI_OK <ip> / WIFI_FAIL
STATUS                    -> STATUS {json status}
```

## 6. Web dashboard & API

- `GET /` — live status dashboard (auto-refresh)
- `GET /api/status` — JSON status (name, state, inputs, uptime, WiFi, IP, RSSI, heap)
- `GET /api/log` — recent state-change log
- `GET /config` — device name / WiFi / webhook settings
- `GET /update` — OTA firmware update (upload .bin, no USB needed)
- `POST /layout` — (LCD builds) display layout JSON, stored in LittleFS
  and rendered immediately; data bindings include clock (NTP), chip
  temperature, heap, IP, and RSSI
- Webhook: JSON POST on every state change when a URL is configured

## 7. Desktop GUI

Native Linux app (Rust + egui) in `desktop/`:

```bash
cd desktop
cargo build --release
./install-kandang.sh   # installs to ~/.local/bin + app menu
espscope
```

Tabs: **Monitor** (live status by IP), **Automatic Design**,
**WiFi Provisioning**, **Flash & Serial**, **Wiring**.

## 8. Troubleshooting

| Symptom | Cause & fix |
|---|---|
| `Permission denied /dev/ttyACM0` | user not in `dialout` group → section 3 |
| No serial port | charge-only cable or wrong USB port; use a data cable |
| Upload timeout | manual download mode: hold BOOT, tap RST, release BOOT |
| White LCD | wrong panel driver (ILI9341 vs ST7789) or pinout; switch env |
| WiFi won't connect | 5GHz SSID (ESP32 is 2.4GHz only), wrong password, weak signal inside a metal enclosure → external IPEX antenna |
| GUI can't open the port | another serial monitor holds it; one program per port |

## 9. Repository layout

```
ESPScope/
├── platformio.ini        # 3 envs: no LCD / LCD ILI9341 / LCD ST7789
├── src/main.cpp          # reference firmware
├── desktop/              # native Linux GUI (Rust + egui)
│   ├── src/main.rs
│   ├── src/catalog.rs    # board / component / power catalog
│   ├── src/designer.rs   # pin assignment, wiring, sketch generation
│   └── install-kandang.sh
├── GUIDE.md              # this document
└── README.md
```

## License

MIT
