# Panduan ESPScope — SPD Monitor + Designer Otomatis

Panduan lengkap dari nol: rakit, flash, provisioning WiFi, pakai GUI desktop,
desain otomatis komponen lain, sampai troubleshooting.

## 1. Gambaran sistem

```
Kontak remote SPD (COM/NO/NC)
        │  (kabel sinyal, BUKAN 230V)
Modul PC817 2 channel  ── isolasi optik ──  ESP32-S3 N8R2
        │                                      │ WiFi
Supply 5V terpisah (GND_iso)          Dashboard web + webhook
                                               │
                                      GUI desktop Linux (Rust)
                                      monitor · desain · provisioning · flash
```

Fungsi utama: memonitor cartridge SPD (mis. Schneider Acti9 iPRD1) lewat
kontak kering COM/NO/NC. Status yang dilaporkan:

| Status | NO | NC | Arti |
|---|---|---|---|
| SEHAT | terbuka | tertutup | cartridge normal |
| RUSAK | tertutup | terbuka | cartridge end-of-life (indikator merah) |
| PUTUS | terbuka | terbuka | kabel putus / supply lapangan mati |
| ERROR_WIRING | tertutup | tertutup | wiring salah / kontak lengket |

## 2. Bahan

- ESP32-S3 N8R2 (flash 8MB, PSRAM 2MB quad)
- Modul PC817 2 channel
- Supply 5V terpisah untuk sisi lapangan opto
- Kabel USB-C data
- (Opsional) LCD TFT SPI 320×240 ILI9341/ST7789 + touch CST816
- (Opsional) box panel, terminal block, kabel sinyal

## 3. Pengkabelan

### Sisi ESP32 (output modul 817)

| Modul 817 | ESP32-S3 |
|---|---|
| VCC | 3V3 |
| GND | GND |
| OUT1 | GPIO18 (kontak NO) |
| OUT2 | GPIO17 (kontak NC) |

> GPIO19/20 di ESP32-S3 adalah jalur USB native, jangan dipakai untuk sinyal.

### Sisi lapangan (input modul)

1. **Cabut 2 jumper kuning** di modul supaya GND input tidak menyambung ke
   GND output (isolasi tetap jalan). Verifikasi pakai multimeter:
   G input ke G output harus putus.
2. Sambungkan:

| Titik | Ke |
|---|---|
| +5V supply terpisah | COM SPD |
| NO SPD | IN1 modul |
| NC SPD | IN2 modul |
| G1 + G2 modul | minus supply 5V (GND_iso) |

3. **GND_iso jangan digabung** ke GND ESP32.
4. Jangan pernah memasukkan 230V ke ESP32/modul. Yang dimonitor hanya
   kontak kering COM/NO/NC; terminal L/N/PE SPD tetap urusan instalasi panel.

Catatan resistor input modul bertanda 302 (3 kΩ): arus LED opto kecil di 5V.
Kalau OUT tidak turun LOW saat kontak tertutup, naikkan supply lapangan ke
12V (masih dalam range modul) atau ganti PC817 satuan + resistor 330 Ω.

### LCD opsional (SPI 320×240)

| LCD | ESP32-S3 |
|---|---|
| MOSI | GPIO11 |
| SCK | GPIO12 |
| MISO | GPIO13 |
| CS | GPIO10 |
| DC | GPIO14 |
| RST | GPIO21 |
| BL | GPIO48 |
| VCC/GND | 3V3 / GND |
| Touch CST816 SDA/SCL | GPIO8 / GPIO9 |

## 4. Persiapan Linux (sekali saja)

User harus bisa membuka port serial:

```bash
sudo usermod -aG dialout $USER
# logout/login lagi, atau untuk langsung bisa tanpa logout:
sudo chmod 666 /dev/ttyACM0
```

Alternatif permanen tanpa grup (rule udev untuk Espressif 303a):

```bash
echo 'SUBSYSTEM=="tty", ATTRS{idVendor}=="303a", MODE="0666"' | sudo tee /etc/udev/rules.d/99-esp32.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Install PlatformIO di venv proyek:

```bash
cd spd-monitor-esp32
python3 -m venv .venv
.venv/bin/pip install platformio
```

## 5. Flash firmware

Colok ESP32 via USB, cek terdeteksi:

```bash
lsusb | grep -i espressif     # 303a:xxxx
ls -l /dev/ttyACM*
```

Pilih varian firmware:

```bash
# tanpa LCD
.venv/bin/pio run -e esp32-s3-n8r2 -t upload

# dengan LCD ILI9341 + layout PanelForge
.venv/bin/pio run -e esp32-s3-n8r2-lcd-ili9341 -t upload

# dengan LCD ST7789 + layout PanelForge
.venv/bin/pio run -e esp32-s3-n8r2-lcd-st7789 -t upload
```

Setting board sudah terkunci di `platformio.ini`: flash 8MB, PSRAM QSPI
(N8R2 bukan OPI), USB CDC on boot, partisi `default_8MB`.

Kalau gagal masuk download mode: tahan tombol **BOOT**, tekan-lepas
**RST/EN**, lepas BOOT, ulangi upload. Port hilang/pindah sesaat setelah
upload itu normal (USB CDC).

Serial monitor:

```bash
.venv/bin/pio device monitor
```

## 6. Provisioning WiFi (3 cara)

### Cara A — GUI desktop via USB (disarankan)

1. Buka GUI, tab **Provisioning WiFi**.
2. **Deteksi board (PING)** — board membalas chip/flash/PSRAM/MAC/status.
3. **Scan WiFi dari ESP32** — daftar SSID + RSSI, klik untuk memilih.
4. Isi password → **Kirim SSID+password via USB**. Tersimpan di NVS,
   board langsung konek dan membalas IP-nya.

### Cara B — AP bawaan

Setelah flash, board membuka AP **SPD-Monitor** (tanpa password).
Sambung ke AP itu, buka `http://192.168.4.1/`, menu Pengaturan,
isi nama panel + SSID + password + webhook opsional, simpan → restart.

### Cara C — serial manual

Protokol baris 115200 baud:

```
PING                      -> PONG {json info board}
SCAN                      -> daftar AP (SSID, RSSI, enkripsi)
WIFI<TAB>ssid<TAB>pass    -> WIFI_SAVED, lalu WIFI_OK <ip> / WIFI_FAIL
STATUS                    -> STATUS {json status SPD}
```

## 7. Dashboard web & API

- `GET /` — dashboard status (auto-refresh 2 detik)
- `GET /api/status` — JSON: panel, status, no_closed, nc_closed, uptime,
  wifi, ip, rssi, free_heap
- `GET /api/log` — log perubahan status
- `GET /config` — form nama panel/WiFi/webhook
- `GET /update` — update firmware OTA (upload .bin, tanpa USB)
- `POST /layout` — (env LCD) layout PanelForge JSON, disimpan di LittleFS
- Webhook: POST JSON `{"panel":...,"status":...}` tiap status berubah,
  bila URL diisi di Pengaturan.

Bind data layout PanelForge: `spd.status`, `spd.no`, `spd.nc`,
`time.hhmm` (NTP WIB), `board.temp`, `board.heap`, `wifi.ip`, `wifi.rssi`.

## 8. GUI desktop native Linux

Program Rust + egui di folder `desktop/`, jalan native (bukan web/Electron).

Build:

```bash
cd desktop
cargo build --release
./install-kandang.sh   # pasang ke ~/.local/bin + menu aplikasi
spd-monitor
```

Tab-tabnya:

- **Monitor** — pantau status SPD via IP ESP32.
- **Desain Otomatis** — katalog board/komponen/power, auto-assign pin,
  diagram wiring, estimasi arus, opsi webserver sesuai spek, ekspor
  `wiring.md` + `designer.ino` + `design.json`.
- **Provisioning WiFi** — deteksi USB, scan, kirim SSID/password.
- **Flash & Serial** — pilih port + varian firmware, build/flash, serial monitor.
- **Wiring** — skema sambungan modul 817 + LCD.

## 9. Designer otomatis (desain alat lain)

Di tab **Desain Otomatis**:

1. Pilih board: S3 N8R2/N16R8/N8R8, S3 2.8" touch, CYD, DevKit klasik,
   C3, C6. Pin terlarang tiap board otomatis dihindari.
2. Tambah komponen dari katalog (~35): PC817, relay 1/2/4ch, SSR,
   ultrasonik HC-SR04, DHT, DS18B20, sensor I2C (BME280, SHT31, MPU6050,
   BH1750, INA219), PZEM-004T, GPS, sensor analog (soil, LDR, MQ, ACS712,
   rain), RFID, LCD/OLED, RS485, SIM800L, microSD, RTC, Ethernet W5500, dll.
3. Pilih modul power: USB, AMS1117, MP1584, LM2596, XL4015, TP4056,
   UPS 18650, supply isolasi 5V, PSU 12V DIN-rail + buck, PoE.
4. Pin ter-assign otomatis: bus I2C/SPI berbagi, analog dipaksa ADC1,
   diagram + tabel wiring + catatan keamanan per komponen langsung tampil.
5. Centang webserver/OTA/layout LCD — program menilai kecocokan dengan
   flash/PSRAM board (mis. flash 4MB = OTA mode sempit, tanpa PSRAM =
   layout dibatasi).
6. **Ekspor** menghasilkan di folder `design/`:
   - `wiring.md` — panduan pengkabelan lengkap
   - `designer.ino` — sketch Arduino siap kembangkan (pin, init komponen,
     WiFi + provisioning serial, webserver bila dipilih)
   - `design.json` — ringkasan desain

## 10. Troubleshooting

| Gejala | Penyebab & solusi |
|---|---|
| `Permission denied /dev/ttyACM0` | user belum grup dialout → langkah 4 |
| Port tidak muncul | kabel charge-only / port USB salah; ganti kabel data, coba port lain |
| Upload gagal / timeout | masuk download mode manual: tahan BOOT, tap RST, lepas BOOT |
| Layar putih (env LCD) | driver panel salah (ILI9341 vs ST7789) atau pin beda; ganti env / cek pinout penjual |
| Status selalu PUTUS | supply lapangan mati, jumper modul belum dicabut, atau arus opto kekecilan (naikkan 12V) |
| Status ERROR_WIRING | NO/NC tertukar/tergabung; cek jalur NO dan NC terpisah, yang gabung hanya COM |
| WiFi tidak konek | SSID 5GHz (ESP32 hanya 2.4GHz), password salah, sinyal lemah di panel besi → antena eksternal IPEX |
| GUI tidak bisa buka port | serial monitor lain masih jalan; tutup dulu (satu port satu program) |

## 11. Struktur repo

```
spd-monitor-esp32/
├── platformio.ini        # 3 env: tanpa LCD / LCD ILI9341 / LCD ST7789
├── src/main.cpp          # firmware SPD monitor + LCD + provisioning
├── desktop/              # GUI native Linux (Rust + egui)
│   ├── src/main.rs
│   ├── src/catalog.rs    # katalog board/komponen/power
│   ├── src/designer.rs   # auto-assign pin, wiring, generate sketch
│   └── install-kandang.sh
├── PANDUAN.md            # dokumen ini
└── README.md
```
