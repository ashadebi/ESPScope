// Designer otomatis: assign pin, wiring, estimasi power, generate sketch.
use crate::catalog::*;

#[derive(Clone)]
pub struct Assigned {
    pub comp: Component,
    pub instance: usize, // 1-based per komponen sama
    pub pins: Vec<(String, String)>, // nama pin -> "GPIO18" / "SDA (GPIO8)" dst
}

pub struct Design {
    pub assigned: Vec<Assigned>,
    pub warnings: Vec<String>,
    pub total_ma: u32,
}

pub fn assign(board: &Board, chosen: &[Component]) -> Design {
    let mut used: Vec<u8> = Vec::new();
    let mut warnings = Vec::new();
    let mut assigned = Vec::new();
    let mut counts: Vec<(&str, usize)> = Vec::new();
    let mut total_ma = 250; // ESP32 + WiFi rata-rata

    // bus bersama dicadangkan bila ada yang butuh
    let need_i2c = chosen.iter().any(|c| c.pins.iter().any(|p| p.kind == PinKind::I2c));
    let need_spi = chosen.iter().any(|c| c.pins.iter().any(|p| p.kind == PinKind::Spi));
    let need_i2s = chosen.iter().any(|c| c.pins.iter().any(|p| p.kind == PinKind::I2s));
    if need_i2s {
        // Clock audio BCK/WS satu sumber bersama untuk semua modul I2S
        // (ADC+DAC sinkron); DIN/DOUT tetap per modul.
        for g in [board.i2s.0, board.i2s.1] {
            if !used.contains(&g) { used.push(g); }
        }
        if !board.gpio.contains(&board.i2s.0) || !board.gpio.contains(&board.i2s.1) {
            warnings.push(format!(
                "Pin I2S BCK GPIO{} / WS GPIO{} mungkin tidak terekspos di {} — cek silkscreen board, sesuaikan wiring/firmware",
                board.i2s.0, board.i2s.1, board.name
            ));
        }
    }
    if need_i2c {
        used.push(board.i2c.0);
        used.push(board.i2c.1);
    }
    if need_spi {
        used.push(board.spi.0);
        used.push(board.spi.1);
        used.push(board.spi.2);
    }

    // Pin preferensi (wiring tetap firmware, mis. LCD di ESP32-S3) dicadangkan
    // di depan supaya komponen lain tidak merebutnya. Hanya berlaku di board
    // ESP32-S3: di chip lain nomor GPIO yang sama bisa pin flash/strapping.
    let honor_preferred = board.chip == "ESP32-S3";
    let mut reserved_preferred: Vec<u8> = Vec::new();
    if honor_preferred {
        for comp in chosen {
            for pin in comp.pins {
                if let Some(g) = pin.preferred_gpio {
                    // Pin bus SPI cocok dengan SPI bawaan board = terpenuhi
                    // walau tidak ada di daftar GPIO bebas (board display).
                    let bus_match = matches!(
                        (pin.name, g),
                        ("MOSI", x) if x == board.spi.0
                    ) || matches!(("SCK", g), ("SCK", x) if x == board.spi.1)
                        || matches!(("MISO", g), ("MISO", x) if x == board.spi.2);
                    if (board.gpio.contains(&g) || bus_match)
                        && !reserved_preferred.contains(&g)
                    {
                        reserved_preferred.push(g);
                        if !used.contains(&g) {
                            used.push(g);
                        }
                    }
                }
            }
        }
    }
    let mut claimed_preferred: Vec<u8> = Vec::new();

    let mut next_free = |used: &mut Vec<u8>, prefer_adc: bool| -> Option<u8> {
        let pool: Vec<u8> = if prefer_adc {
            board.adc1.iter().cloned().chain(board.gpio.iter().cloned()).collect()
        } else {
            board.gpio.to_vec()
        };
        for g in pool {
            if prefer_adc && !board.adc1.contains(&g) {
                continue;
            }
            if !used.contains(&g) {
                used.push(g);
                return Some(g);
            }
        }
        None
    };

    for comp in chosen {
        total_ma += comp.current_ma;
        let n = {
            let e = counts.iter_mut().find(|(id, _)| *id == comp.id);
            match e {
                Some((_, c)) => {
                    *c += 1;
                    *c
                }
                None => {
                    counts.push((comp.id, 1));
                    1
                }
            }
        };
        let mut pins = Vec::new();
        for pin in comp.pins {
            // Pin preferensi: pakai persis bila board S3 punya pin itu dan
            // belum diklaim instance lain; selain itu fallback auto-assign
            // + peringatan (diagram/list/export semua membaca hasil ini).
            let preferred_label: Option<String> = match pin.preferred_gpio {
                Some(g) if honor_preferred && reserved_preferred.contains(&g)
                    && !claimed_preferred.contains(&g) =>
                {
                    claimed_preferred.push(g);
                    Some(match pin.kind {
                        PinKind::Spi => match pin.name {
                            "MOSI" => format!("GPIO{g} (MOSI)"),
                            "SCK" => format!("GPIO{g} (SCK)"),
                            "MISO" => format!("GPIO{g} (MISO)"),
                            _ => format!("GPIO{g} (CS)"),
                        },
                        PinKind::I2s => format!("GPIO{g} ({})", pin.name),
                        _ => format!("GPIO{g}"),
                    })
                }
                Some(g) if honor_preferred => {
                    warnings.push(format!(
                        "{} pin {}: GPIO{} (pin tetap firmware) tidak tersedia di {} — dipakai pin pengganti, sesuaikan wiring/firmware",
                        comp.name, pin.name, g, board.name
                    ));
                    None
                }
                _ => None,
            };
            let label = if let Some(l) = preferred_label {
                l
            } else { match pin.kind {
                PinKind::I2c => {
                    if pin.name == "SDA" {
                        format!("GPIO{} (SDA)", board.i2c.0)
                    } else {
                        format!("GPIO{} (SCL)", board.i2c.1)
                    }
                }
                PinKind::Spi => match pin.name {
                    "MOSI" => format!("GPIO{} (MOSI)", board.spi.0),
                    "SCK" => format!("GPIO{} (SCK)", board.spi.1),
                    "MISO" => format!("GPIO{} (MISO)", board.spi.2),
                    _ => match next_free(&mut used, false) {
                        Some(g) => format!("GPIO{g} (CS)"),
                        None => "KEHABISAN PIN".into(),
                    },
                },
                PinKind::AnalogIn => match next_free(&mut used, true) {
                    Some(g) => format!("GPIO{g} (ADC1)"),
                    None => {
                        warnings.push(format!(
                            "{}: pin ADC1 habis di {} — kurangi sensor analog / pakai ADS1115 I2C",
                            comp.name, board.name
                        ));
                        "KEHABISAN ADC1".into()
                    }
                },
                PinKind::I2s => match pin.name {
                    "BCK" => format!("GPIO{} (BCK)", board.i2s.0),
                    "WS" => format!("GPIO{} (WS)", board.i2s.1),
                    _ => match next_free(&mut used, false) {
                        Some(g) => format!("GPIO{g} ({})", pin.name),
                        None => "KEHABISAN PIN".into(),
                    },
                },
                PinKind::Uart => match next_free(&mut used, false) {
                    Some(g) => format!("GPIO{g}"),
                    None => "KEHABISAN PIN".into(),
                },
                _ => match next_free(&mut used, false) {
                    Some(g) => format!("GPIO{g}"),
                    None => {
                        warnings.push(format!(
                            "{}: GPIO habis di {} — kurangi komponen / ganti board lebih besar",
                            comp.name, board.name
                        ));
                        "KEHABISAN PIN".into()
                    }
                },
            } };
            pins.push((pin.name.to_string(), label));
        }
        assigned.push(Assigned { comp: comp.clone(), instance: n, pins });
    }

    if board.psram_mb == 0
        && chosen.iter().any(|c| c.id.starts_with("lcd-"))
    {
        warnings.push(
            "Board tanpa PSRAM + LCD TFT: layout PanelForge dibatasi (maks 10 screen x 32 widget), hindari gambar besar."
                .into(),
        );
    }
    Design { assigned, warnings, total_ma }
}

pub fn webserver_advice(board: &Board, want_web: bool, want_ota: bool, want_lcd_layout: bool) -> Vec<String> {
    let mut v = Vec::new();
    if !want_web {
        v.push("Webserver: MATI — firmware ramping, cocok node sensor baterai. Provisioning WiFi tetap via USB serial/AP sementara.".into());
        return v;
    }
    v.push(format!(
        "Webserver: NYALA di {} (flash {}MB, PSRAM {}MB) — dashboard status + form config di port 80.",
        board.name, board.flash_mb, board.psram_mb
    ));
    if want_ota {
        if board.flash_mb >= 8 {
            v.push("OTA update: didukung (partisi app ganda muat di flash >=8MB).".into());
        } else {
            v.push("OTA update: flash 4MB sempit — pakai partisi minimal OTA (app ~1.9MB x2) atau update via USB saja.".into());
        }
    }
    if want_lcd_layout {
        if board.psram_mb >= 2 {
            v.push("Layout PanelForge di LCD: didukung penuh (PSRAM ada).".into());
        } else {
            v.push("Layout PanelForge di LCD: mode hemat — maks 10 screen x 32 widget, tanpa aset gambar.".into());
        }
    }
    v
}

pub fn wiring_markdown(
    board: &Board,
    design: &Design,
    power: &PowerModule,
    advice: &[String],
) -> String {
    let mut s = String::new();
    s += &format!("# Desain otomatis — {}\n\n", board.name);
    s += &format!(
        "- Chip: {} | Flash {}MB | PSRAM {}MB | {}\n- Pin terlarang/cadangan: {}\n- I2C bawaan: SDA GPIO{}, SCL GPIO{} | SPI: MOSI GPIO{}, SCK GPIO{}, MISO GPIO{} | I2S audio: BCK GPIO{}, WS GPIO{} (clock bersama)\n\n",
        board.chip, board.flash_mb, board.psram_mb, board.wifi, board.reserved,
        board.i2c.0, board.i2c.1, board.spi.0, board.spi.1, board.spi.2, board.i2s.0, board.i2s.1
    );
    s += &format!(
        "## Urutan pin board (atas ke bawah, cocokkan silkscreen fisik)\n\n- Kiri: {}\n- Kanan: {}\n\n",
        board.pins_left.join(" · "),
        board.pins_right.join(" · ")
    );
    s += "## Pengkabelan\n\n| Komponen | Pin modul | Sambung ke | Power |\n|---|---|---|---|\n";
    for a in &design.assigned {
        let name = if a.instance > 1 {
            format!("{} #{}", a.comp.name, a.instance)
        } else {
            a.comp.name.to_string()
        };
        for (pin, gpio) in &a.pins {
            s += &format!("| {} | {} | {} | {} |\n", name, pin, gpio, a.comp.vcc);
        }
        s += &format!("| {} | GND | GND bersama | - |\n", name);
    }
    s += "\n## Catatan per komponen\n\n";
    for a in &design.assigned {
        s += &format!("- **{}**: {} (library: {})\n  - Urutan pin modul: {}\n", a.comp.name, a.comp.note, a.comp.lib, a.comp.pin_order);
    }
    s += &format!(
        "\n## Power\n\n- Pilihan: **{}** (output {}, maks ~{}mA)\n- Estimasi kebutuhan total: **~{}mA** (termasuk ESP32+WiFi ~250mA)\n- {}\n",
        power.name, power.out, power.max_ma, design.total_ma, power.note
    );
    if design.total_ma > power.max_ma {
        s += &format!(
            "- ⚠️ Estimasi {}mA MELEBIHI kemampuan {} ({}mA) — naikkan modul power / pisahkan rel beban.\n",
            design.total_ma, power.name, power.max_ma
        );
    }
    s += "\n## Webserver & fitur\n\n";
    for a in advice {
        s += &format!("- {a}\n");
    }
    if !design.warnings.is_empty() {
        s += "\n## Peringatan\n\n";
        for w in &design.warnings {
            s += &format!("- ⚠️ {w}\n");
        }
    }
    s += "\n## Provisioning WiFi\n\n1. Colok ESP32 via USB, buka tab Provisioning di GUI.\n2. Klik Deteksi (PING) lalu Scan WiFi.\n3. Pilih SSID, isi password, Kirim via USB — tersimpan di NVS, board langsung konek.\n";
    s
}

pub fn sketch(
    board: &Board,
    design: &Design,
    want_web: bool,
    ssid: &str,
) -> String {
    let mut s = String::new();
    s += &format!(
        "// Desain otomatis SPD Monitor Designer\n// Board: {} ({} flash {}MB PSRAM {}MB)\n// Provisioning WiFi via serial: PING | SCAN | WIFI<tab>ssid<tab>pass\n#include <WiFi.h>\n#include <Preferences.h>\n",
        board.name, board.chip, board.flash_mb, board.psram_mb
    );
    if want_web {
        s += "#include <WebServer.h>\nWebServer server(80);\n";
    }
    let need_i2c = design.assigned.iter().any(|a| a.comp.pins.iter().any(|p| p.kind == PinKind::I2c));
    let need_spi = design.assigned.iter().any(|a| a.comp.pins.iter().any(|p| p.kind == PinKind::Spi));
    if need_i2c {
        s += "#include <Wire.h>\n";
    }
    if need_spi {
        s += "#include <SPI.h>\n";
    }
    let need_i2s = design.assigned.iter().any(|a| a.comp.pins.iter().any(|p| p.kind == PinKind::I2s));
    if need_i2s {
        s += "#include <driver/i2s_std.h>  // audio I2S: BCK/WS clock bersama, DIN/DOUT per modul\n";
    }
    s += "\n// ---- Pin hasil auto-assign ----\n";
    for a in &design.assigned {
        for (pin, gpio) in &a.pins {
            if let Some(num) = gpio.strip_prefix("GPIO").and_then(|g| {
                g.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().ok()
            }) {
                let cname = format!(
                    "PIN_{}_{}{}",
                    a.comp.id.replace('-', "_").to_uppercase(),
                    pin.replace(['+', '-'], "_").to_uppercase(),
                    if a.instance > 1 { format!("_{}", a.instance) } else { String::new() }
                );
                s += &format!("#define {cname} {num}  // {} {}\n", a.comp.name, pin);
            }
        }
    }
    s += &format!(
        "\nPreferences prefs;\nString cfgSsid, cfgPass;\n\nvoid setup() {{\n  Serial.begin(115200);\n"
    );
    if need_i2c {
        s += &format!("  Wire.begin({}, {});  // SDA, SCL\n", board.i2c.0, board.i2c.1);
    }
    if need_spi {
        s += &format!(
            "  SPI.begin({}, {}, {});  // SCK, MISO, MOSI\n",
            board.spi.1, board.spi.2, board.spi.0
        );
    }
    for a in &design.assigned {
        let mut snip = a.comp.snippet.to_string();
        for (pin, gpio) in &a.pins {
            if let Some(num) = gpio.strip_prefix("GPIO").and_then(|g| {
                g.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().ok()
            }) {
                snip = snip.replace(&format!("{{PIN:{pin}}}"), &num.to_string());
            }
        }
        s += &format!("  // {} (library: {})\n  {}\n", a.comp.name, a.comp.lib, snip);
    }
    s += &format!(
        "  prefs.begin(\"designer\", false);\n  cfgSsid = prefs.getString(\"ssid\", \"{}\");\n  cfgPass = prefs.getString(\"pass\", \"\");\n  WiFi.mode(WIFI_AP_STA);\n  WiFi.softAP(\"ESP32-Setup\");\n  if (!cfgSsid.isEmpty()) WiFi.begin(cfgSsid.c_str(), cfgPass.c_str());\n",
        ssid.replace('"', "")
    );
    if want_web {
        s += "  server.on(\"/\", []() { server.send(200, \"text/html\", \"<h1>ESP32 Designer</h1><p>IP: \" + WiFi.localIP().toString() + \"</p>\"); });\n  server.begin();\n";
    }
    s += "}\n\nvoid loop() {\n";
    if want_web {
        s += "  server.handleClient();\n";
    }
    s += "  // provisioning serial: PING / SCAN / WIFI<tab>ssid<tab>pass\n  static String line;\n  while (Serial.available()) {\n    char c = Serial.read();\n    if (c == '\\n') {\n      line.trim();\n      if (line == \"PING\") Serial.println(\"PONG {\\\"chip\\\":\\\"ESP32\\\"}\");\n      else if (line == \"SCAN\") {\n        int n = WiFi.scanNetworks();\n        Serial.printf(\"SCAN_BEGIN %d\\n\", n);\n        for (int i = 0; i < n; i++) Serial.printf(\"AP\\t%s\\t%d\\t%d\\n\", WiFi.SSID(i).c_str(), WiFi.RSSI(i), (int)WiFi.encryptionType(i));\n        Serial.println(\"SCAN_END\");\n      } else if (line.startsWith(\"WIFI\\t\")) {\n        int t = line.indexOf('\\t', 5);\n        cfgSsid = line.substring(5, t); cfgPass = line.substring(t + 1);\n        prefs.putString(\"ssid\", cfgSsid); prefs.putString(\"pass\", cfgPass);\n        WiFi.begin(cfgSsid.c_str(), cfgPass.c_str());\n        Serial.println(\"WIFI_SAVED \" + cfgSsid);\n      }\n      line = \"\";\n    } else line += c;\n  }\n  delay(10);\n}\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(id: &str) -> &'static Board {
        BOARDS.iter().find(|b| b.id == id).unwrap()
    }
    fn comp(id: &str) -> Component {
        COMPONENTS.iter().find(|c| c.id == id).unwrap().clone()
    }
    fn pin_map(d: &Design, idx: usize) -> Vec<(String, String)> {
        d.assigned[idx].pins.clone()
    }

    #[test]
    fn lcd_ili9341_exact_firmware_pins_on_s3_n8r2() {
        let d = assign(board("s3-n8r2"), &[comp("lcd-ili9341")]);
        assert_eq!(
            pin_map(&d, 0),
            vec![
                ("MOSI".into(), "GPIO11 (MOSI)".into()),
                ("SCK".into(), "GPIO12 (SCK)".into()),
                ("MISO".into(), "GPIO13 (MISO)".into()),
                ("CS".into(), "GPIO10 (CS)".into()),
                ("DC".into(), "GPIO14".into()),
                ("RST".into(), "GPIO21".into()),
                ("BL".into(), "GPIO48".into()),
                ("T_CS".into(), "GPIO15".into()),
            ]
        );
        assert!(d.warnings.is_empty(), "warnings: {:?}", d.warnings);
        // Satu sumber assignment: wiring.md + sketch memakai map yang sama.
        let md = wiring_markdown(board("s3-n8r2"), &d, &POWER[0], &[]);
        assert!(md.contains("| CS | GPIO10 (CS) |"), "{md}");
        assert!(md.contains("| T_CS | GPIO15 |"), "{md}");
        let ino = sketch(board("s3-n8r2"), &d, false, "");
        assert!(ino.contains("#define PIN_LCD_ILI9341_CS 10"), "{ino}");
        assert!(ino.contains("#define PIN_LCD_ILI9341_T_CS 15"), "{ino}");
        assert!(ino.contains("#define PIN_LCD_ILI9341_BL 48"), "{ino}");
    }

    #[test]
    fn lcd_st7789_exact_firmware_pins_on_s3_n8r2() {
        let d = assign(board("s3-n8r2"), &[comp("lcd-st7789")]);
        let m = pin_map(&d, 0);
        assert_eq!(m[3], ("CS".into(), "GPIO10 (CS)".into()));
        assert_eq!(m[4], ("DC".into(), "GPIO14".into()));
        assert_eq!(m[5], ("RST".into(), "GPIO21".into()));
        assert_eq!(m[6], ("BL".into(), "GPIO48".into()));
        assert!(d.warnings.is_empty(), "warnings: {:?}", d.warnings);
    }

    #[test]
    fn other_components_do_not_steal_lcd_pins() {
        // Relay dipilih sebelum LCD: pin LCD tetap dicadangkan.
        let d = assign(board("s3-n8r2"), &[comp("relay-4ch"), comp("lcd-ili9341")]);
        let lcd = pin_map(&d, 1);
        assert_eq!(lcd[3].1, "GPIO10 (CS)");
        assert_eq!(lcd[7].1, "GPIO15");
        for (_, g) in pin_map(&d, 0) {
            assert!(
                !["GPIO10", "GPIO14", "GPIO15", "GPIO21", "GPIO48"]
                    .iter()
                    .any(|r| g.starts_with(r)),
                "relay merebut pin LCD: {g}"
            );
        }
    }

    #[test]
    fn regression_plain_component_assignment_unchanged() {
        let d = assign(board("s3-n8r2"), &[comp("relay-1ch")]);
        assert_eq!(pin_map(&d, 0), vec![("IN".into(), "GPIO4".into())]);
        let d = assign(board("s3-n8r2"), &[comp("rc522")]);
        let m = pin_map(&d, 0);
        assert_eq!(m[0].1, "GPIO12 (SCK)");
        assert_eq!(m[1].1, "GPIO11 (MOSI)");
        assert_eq!(m[2].1, "GPIO13 (MISO)");
        assert_eq!(m[3].1, "GPIO4 (CS)");
    }

    #[test]
    fn catalog_has_audio_adc_dac_components() {
        assert_eq!(COMPONENTS.len(), 53);
        for id in ["dac-pcm5102", "adc-pcm1808", "codec-pcm3168", "amp-max98357a", "codec-es8388"] {
            let c = comp(id);
            assert_eq!(c.category, "Audio DSP", "{id}");
            assert!(c.pins.iter().any(|p| p.name == "BCK" && p.kind == PinKind::I2s), "{id} BCK");
            assert!(c.pins.iter().any(|p| p.name == "WS" && p.kind == PinKind::I2s), "{id} WS");
        }
    }

    #[test]
    fn i2s_adc_dac_shared_clock_no_lcd_conflict_on_s3() {
        // DSP sisip stereo + LCD sekaligus: BCK6/WS7 bersama, DIN16, DOUT4,
        // tidak merebut pin LCD 10-15/21/48.
        let d = assign(board("s3-n8r2"), &[comp("adc-pcm1808"), comp("dac-pcm5102"), comp("lcd-ili9341")]);
        assert_eq!(pin_map(&d, 0), vec![
            ("BCK".into(), "GPIO6 (BCK)".into()),
            ("WS".into(), "GPIO7 (WS)".into()),
            ("DOUT".into(), "GPIO4 (DOUT)".into()),
        ]);
        assert_eq!(pin_map(&d, 1), vec![
            ("BCK".into(), "GPIO6 (BCK)".into()),
            ("WS".into(), "GPIO7 (WS)".into()),
            ("DIN".into(), "GPIO16 (DIN)".into()),
        ]);
        let lcd = pin_map(&d, 2);
        assert_eq!(lcd[3].1, "GPIO10 (CS)");
        assert_eq!(lcd[7].1, "GPIO15");
        assert!(d.warnings.is_empty(), "warnings: {:?}", d.warnings);
        // Export konsisten dengan assignment yang sama.
        let md = wiring_markdown(board("s3-n8r2"), &d, &POWER[0], &[]);
        assert!(md.contains("| DIN | GPIO16 (DIN) |"), "{md}");
        assert!(md.contains("I2S audio: BCK GPIO6, WS GPIO7"), "{md}");
        let ino = sketch(board("s3-n8r2"), &d, false, "");
        assert!(ino.contains("#define PIN_DAC_PCM5102_DIN 16"), "{ino}");
        assert!(ino.contains("#define PIN_ADC_PCM1808_DOUT 4"), "{ino}");
        assert!(ino.contains("driver/i2s_std.h"), "{ino}");
    }

    #[test]
    fn i2s_three_dac_share_clock_distinct_data() {
        // 3x PCM5102 (5.1): clock bersama, DIN pertama GPIO16, berikutnya
        // pin bebas berbeda (bukan bentrok diam-diam) + peringatan.
        let d = assign(board("s3-n8r2"), &[comp("dac-pcm5102"), comp("dac-pcm5102"), comp("dac-pcm5102")]);
        let dins: Vec<String> = (0..3).map(|i| pin_map(&d, i)[2].1.clone()).collect();
        assert_eq!(dins[0], "GPIO16 (DIN)");
        assert_ne!(dins[1], dins[0]);
        assert_ne!(dins[2], dins[0]);
        assert_ne!(dins[1], dins[2]);
        for i in 0..3 {
            assert_eq!(pin_map(&d, i)[0].1, "GPIO6 (BCK)");
            assert_eq!(pin_map(&d, i)[1].1, "GPIO7 (WS)");
        }
        assert!(!d.warnings.is_empty(), "DIN pengganti harus diperingatkan");
    }

    #[test]
    fn i2s_codec_and_amp_assignment() {
        let d = assign(board("s3-n8r2"), &[comp("codec-es8388")]);
        let m = pin_map(&d, 0);
        assert_eq!(m[2].1, "GPIO16 (DIN)");
        assert_eq!(m[3].1, "GPIO4 (DOUT)");
        assert_eq!(m[4].1, "GPIO8 (SDA)");
        assert_eq!(m[5].1, "GPIO9 (SCL)");
        let d = assign(board("s3-n8r2"), &[comp("amp-max98357a"), comp("relay-1ch")]);
        assert_eq!(pin_map(&d, 0)[2].1, "GPIO16 (DIN)");
        // Relay tidak merebut clock/data I2S (6/7/16).
        assert!(!["GPIO6", "GPIO7", "GPIO16"].iter().any(|r| pin_map(&d, 1)[0].1.starts_with(r)));
    }

    #[test]
    fn second_lcd_falls_back_with_warning() {
        let d = assign(board("s3-n8r2"), &[comp("lcd-ili9341"), comp("lcd-ili9341")]);
        assert_eq!(pin_map(&d, 0)[3].1, "GPIO10 (CS)");
        assert_ne!(pin_map(&d, 1)[3].1, "GPIO10 (CS)");
        assert!(!d.warnings.is_empty());
    }
}
