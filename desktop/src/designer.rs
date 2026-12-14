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
    if need_i2c {
        used.push(board.i2c.0);
        used.push(board.i2c.1);
    }
    if need_spi {
        used.push(board.spi.0);
        used.push(board.spi.1);
        used.push(board.spi.2);
    }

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
            let label = match pin.kind {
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
            };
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
        "- Chip: {} | Flash {}MB | PSRAM {}MB | {}\n- Pin terlarang/cadangan: {}\n- I2C bawaan: SDA GPIO{}, SCL GPIO{} | SPI: MOSI GPIO{}, SCK GPIO{}, MISO GPIO{}\n\n",
        board.chip, board.flash_mb, board.psram_mb, board.wifi, board.reserved,
        board.i2c.0, board.i2c.1, board.spi.0, board.spi.1, board.spi.2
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
