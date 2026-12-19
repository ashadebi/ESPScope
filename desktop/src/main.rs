// SPD Monitor Desktop — GUI native Linux (Rust + egui)
// Monitor status SPD dari ESP32-S3 lewat HTTP, flash firmware via PlatformIO,
// dan serial monitor /dev/ttyACM* — semua dari satu jendela.
mod catalog;
mod designer;
use catalog::*;
use eframe::egui;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Katalog binding layout: (grup, [(bind, label Indonesia)]).
/// Parity dengan firmware src/main.cpp bindText() (LCD + /display JS) —
/// dijaga unit test `binding_catalog_parity`.
const BINDINGS: &[(&str, &[(&str, &str)])] = &[
    ("SPD / kontak", &[
        ("spd.status", "Status SPD"),
        ("spd.no", "Kontak NO"),
        ("spd.nc", "Kontak NC"),
    ]),
    ("Sensor", &[
        ("sensor.temp", "Suhu sensor"),
        ("sensor.hum", "Kelembaban sensor"),
        ("sensor.press", "Tekanan udara"),
        ("sensor.type", "Tipe sensor"),
        ("sensor.age", "Umur data sensor (detik)"),
    ]),
    ("Board ESP32", &[
        ("board.temp", "Suhu chip"),
        ("board.heap", "Heap bebas (%)"),
        ("board.heap_kb", "Heap bebas (KB)"),
        ("board.uptime", "Uptime board"),
        ("board.uptime_s", "Uptime (detik)"),
        ("board.chip", "Tipe chip"),
        ("board.mac", "MAC address"),
        ("board.panel", "Nama panel"),
        ("board.flash_mb", "Ukuran flash"),
        ("board.psram", "PSRAM"),
    ]),
    ("WiFi", &[
        ("wifi.ip", "Alamat IP"),
        ("wifi.rssi", "Kuat sinyal (dBm)"),
        ("wifi.ssid", "Nama WiFi (SSID)"),
        ("wifi.status", "Status WiFi"),
    ]),
    ("Waktu", &[
        ("time.hhmm", "Jam (HH:MM)"),
        ("time.hhmmss", "Jam + detik"),
        ("time.date", "Tanggal"),
        ("time.day", "Nama hari"),
        ("time.datetime", "Hari + tanggal + jam"),
    ]),
    ("GPIO / relay (ON/OFF)", &[
        ("gpio.4", "GPIO4 (relay/LED umum)"),
        ("gpio.5", "GPIO5 (relay/LED umum)"),
        ("gpio.16", "GPIO16"),
        ("gpio.35", "GPIO35"),
    ]),
    ("Cuaca & Tren", &[
        ("weather.temp", "Suhu cuaca luar"),
        ("weather.hum", "Kelembaban luar"),
        ("weather.cond", "Kondisi cuaca"),
        ("weather.wind", "Kecepatan angin"),
        ("weather.city", "Nama kota cuaca"),
        ("weather.today_max", "Suhu maks hari ini"),
        ("weather.today_min", "Suhu min hari ini"),
        ("weather.tomorrow_cond", "Cuaca besok"),
        ("weather.tomorrow_max", "Suhu maks besok"),
        ("weather.tomorrow_min", "Suhu min besok"),
        ("air.pm25", "Debu PM2.5"),
        ("air.pm10", "Debu PM10"),
        ("air.aqi", "Indeks kualitas udara (AQI)"),
        ("crypto.btc", "Harga Bitcoin (BTC)"),
        ("crypto.eth", "Harga Ethereum (ETH)"),
    ]),
    ("DSP Audio", &[
        ("dsp.vol", "Volume DSP (dB)"),
        ("dsp.eq1", "EQ band 1 gain (dB)"),
        ("dsp.eq2", "EQ band 2 gain (dB)"),
        ("dsp.eq3", "EQ band 3 gain (dB)"),
        ("dsp.eq4", "EQ band 4 gain (dB)"),
        ("dsp.eq5", "EQ band 5 gain (dB)"),
        ("dsp.xo_freq", "Frekuensi crossover DSP"),
        ("dsp.mode", "Mode DSP (stereo/5.1)"),
    ]),
    ("MQTT", &[
        ("mqtt.topic", "Topic MQTT"),
        ("mqtt.broker", "Broker MQTT"),
        ("mqtt.last", "Publish terakhir"),
    ]),
];
fn binding_label(bind: &str) -> String {
    if bind.is_empty() { return "(teks tetap)".into(); }
    for (_, items) in BINDINGS {
        for (b, label) in *items {
            if *b == bind { return format!("{label} ({b})"); }
        }
    }
    bind.to_string() // bind bebas, mis. gpio.7
}
/// Nilai contoh untuk preview kanvas editor per binding.
fn binding_sample(bind: &str, status_ok: bool, status: &str, ip: &str) -> String {
    match bind {
        "spd.status" => if status_ok { status.to_string() } else { "SEHAT".into() },
        "spd.no" => "terbuka".into(),
        "spd.nc" => "TERTUTUP".into(),
        "sensor.temp" => "28.4C".into(),
        "sensor.hum" => "65%".into(),
        "sensor.press" => "1012hPa".into(),
        "sensor.type" => "DHT22".into(),
        "sensor.age" => "3 dtk".into(),
        "board.temp" => "42C".into(),
        "board.heap" => "82%".into(),
        "board.heap_kb" => "214KB".into(),
        "board.uptime" => "1d 02:03:04".into(),
        "board.uptime_s" => "93784 dtk".into(),
        "board.chip" => "ESP32-S3".into(),
        "board.mac" => "10:BD:A3:61:BA:F4".into(),
        "board.panel" => "Panel SPD".into(),
        "board.flash_mb" => "8MB".into(),
        "board.psram" => "2MB".into(),
        "wifi.ip" => if status_ok { ip.to_string() } else { "192.168.4.1".into() },
        "wifi.rssi" => "-55 dBm".into(),
        "wifi.ssid" => "Artorius".into(),
        "wifi.status" => "terhubung".into(),
        "time.hhmm" => "17:56".into(),
        "time.hhmmss" => "17:56:08".into(),
        "time.date" => "17-12-2026".into(),
        "time.day" => "Kamis".into(),
        "time.datetime" => "Kamis 17-12-2026 17:56".into(),
        "weather.temp" => "31.2C".into(),
        "weather.hum" => "70%".into(),
        "weather.cond" => "Berawan sebagian".into(),
        "weather.wind" => "12.5 km/j".into(),
        "weather.city" => "Surabaya".into(),
        "weather.today_max" => "33.1C".into(),
        "weather.today_min" => "25.4C".into(),
        "weather.tomorrow_cond" => "Hujan ringan".into(),
        "weather.tomorrow_max" => "32.0C".into(),
        "weather.tomorrow_min" => "25.0C".into(),
        "air.pm25" => "18 ug/m3".into(),
        "air.pm10" => "32 ug/m3".into(),
        "air.aqi" => "58".into(),
        "crypto.btc" => "$97,123".into(),
        "crypto.eth" => "$3,421".into(),
        "dsp.vol" => "-6.0 dB".into(),
        "dsp.eq1" => "+3.0 dB".into(),
        "dsp.eq2" => "+1.0 dB".into(),
        "dsp.eq3" => "0.0 dB".into(),
        "dsp.eq4" => "+1.5 dB".into(),
        "dsp.eq5" => "+2.0 dB".into(),
        "dsp.xo_freq" => "120 Hz".into(),
        "dsp.mode" => "5.1".into(),
        "mqtt.topic" => "espscope/telemetry".into(),
        "mqtt.broker" => "broker.hivemq.com".into(),
        "mqtt.last" => "OK 12 dtk lalu".into(),
        b if b.starts_with("gpio.") => "OFF".into(),
        _ => String::new(),
    }
}

#[derive(Default, Clone)]
struct Status {
    panel: String,
    status: String,
    no_closed: bool,
    nc_closed: bool,
    uptime: String,
    wifi: String,
    ip: String,
    rssi: i64,
    ok: bool,
    err: String,
    gpio: Vec<(i32, bool)>,
}

enum Msg {
    Status(Status),
    Log(String),
    FlashDone(bool),
    ApList(Vec<(String, i32)>),
    ProvDone(String),
    LayoutPoll(Status),
    LayoutLiveResult(i32, Option<bool>, String),
    IpDetected(Option<(String, String)>, bool), // (ip, sumber), force
    LayoutImported(Result<ImportedLayout, String>),
    BoardNameResult(Result<String, String>),
    DspResult(Result<DspState, String>),
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Monitor,
    Live,
    Editor,
    Desain,
    Provisioning,
    Flash,
    Wiring,
    Alert,
    Dsp,
}

#[derive(Clone)]
struct LayoutWidget {
    kind: String,   // text | value | clock | gauge | button
    label: String,
    bind: String,
    x: f32, y: f32, w: f32, h: f32,
    action: String,        // "" | backlight.toggle | screen.next | screen.prev
                           // | screen.goto | gpio.toggle | gpio.set | mqtt.publish
    action_target: String, // screen id (goto) / topic (mqtt.publish)
    action_pin: i32,       // gpio.toggle / gpio.set
    action_value: i32,     // gpio.set 0/1
    min: f32, max: f32,    // gauge
    unit: String,          // satuan gauge/value, mis. "C" "%"
    font_size: i32,        // px ruang desain 320x240; 0 = auto proporsional
    color: String,         // warna teks "#RRGGBB"; kosong = ikut tema
    bg_color: String,      // warna latar widget; kosong = ikut tema
    accent: String,        // warna tombol/gauge/switch; kosong = ikut tema
    switch_on: bool,       // state preview switch di editor
}
fn lw(kind: &str, label: &str, bind: &str, x: f32, y: f32, w: f32, h: f32) -> LayoutWidget {
    LayoutWidget {
        kind: kind.into(), label: label.into(), bind: bind.into(),
        x, y, w, h,
        action: String::new(), action_target: String::new(),
        action_pin: 4, action_value: 1, min: 0.0, max: 100.0, unit: String::new(),
        font_size: 0, color: String::new(), bg_color: String::new(),
        accent: String::new(), switch_on: false,
    }
}
fn default_layout() -> Vec<LayoutWidget> {
    vec![
        lw("text", "ESPScope", "", 10.0, 8.0, 300.0, 28.0),
        lw("value", "Status", "spd.status", 10.0, 44.0, 300.0, 64.0),
        lw("value", "Suhu", "sensor.temp", 10.0, 118.0, 145.0, 52.0),
        lw("value", "Kelembaban", "sensor.hum", 165.0, 118.0, 145.0, 52.0),
        lw("clock", "", "time.hhmm", 10.0, 180.0, 145.0, 48.0),
        lw("value", "IP", "wifi.ip", 165.0, 180.0, 145.0, 48.0),
    ]
}
// Template v2 (dari templates-v2.json): (nama template, nama screen, widgets)
fn layout_templates() -> Vec<(&'static str, &'static str, Vec<LayoutWidget>)> {
    let mut sensor = vec![
        lw("text", "Sensor", "", 10.0, 8.0, 200.0, 28.0),
        lw("clock", "", "time.hhmm", 220.0, 8.0, 90.0, 28.0),
        lw("gauge", "Suhu", "sensor.temp", 10.0, 44.0, 145.0, 76.0),
        lw("gauge", "Kelembaban", "sensor.hum", 165.0, 44.0, 145.0, 76.0),
        lw("value", "Tekanan", "sensor.press", 10.0, 130.0, 145.0, 52.0),
        lw("gauge", "WiFi", "wifi.rssi", 165.0, 130.0, 145.0, 52.0),
        lw("button", "Backlight", "", 10.0, 192.0, 145.0, 40.0),
        lw("value", "IP", "wifi.ip", 165.0, 192.0, 145.0, 40.0),
    ];
    sensor[2].max = 50.0;
    sensor[5].min = -90.0; sensor[5].max = -30.0;
    sensor[6].action = "backlight.toggle".into();
    let mut jam = vec![
        lw("clock", "", "time.hhmm", 10.0, 30.0, 300.0, 90.0),
        lw("value", "IP", "wifi.ip", 10.0, 135.0, 145.0, 52.0),
        lw("value", "Sinyal", "wifi.rssi", 165.0, 135.0, 145.0, 52.0),
        lw("button", "Backlight", "", 10.0, 197.0, 300.0, 36.0),
    ];
    jam[3].action = "backlight.toggle".into();
    let mut board = vec![
        lw("text", "ESP32-S3", "", 10.0, 8.0, 300.0, 28.0),
        lw("gauge", "Heap bebas", "board.heap", 10.0, 44.0, 300.0, 64.0),
        lw("gauge", "Suhu chip", "board.temp", 10.0, 118.0, 145.0, 64.0),
        lw("gauge", "WiFi", "wifi.rssi", 165.0, 118.0, 145.0, 64.0),
        lw("value", "IP", "wifi.ip", 10.0, 192.0, 300.0, 40.0),
    ];
    board[3].min = -90.0; board[3].max = -30.0;
    let mut dsp = vec![
        lw("text", "DSP Audio", "", 10.0, 8.0, 190.0, 28.0),
        lw("value", "Mode", "dsp.mode", 210.0, 8.0, 100.0, 28.0),
        lw("gauge", "Volume", "dsp.vol", 10.0, 44.0, 300.0, 52.0),
        lw("gauge", "EQ1", "dsp.eq1", 10.0, 104.0, 56.0, 64.0),
        lw("gauge", "EQ2", "dsp.eq2", 70.0, 104.0, 56.0, 64.0),
        lw("gauge", "EQ3", "dsp.eq3", 130.0, 104.0, 56.0, 64.0),
        lw("gauge", "EQ4", "dsp.eq4", 190.0, 104.0, 56.0, 64.0),
        lw("gauge", "EQ5", "dsp.eq5", 250.0, 104.0, 60.0, 64.0),
        lw("value", "Crossover", "dsp.xo_freq", 10.0, 176.0, 145.0, 52.0),
        lw("value", "IP", "wifi.ip", 165.0, 176.0, 145.0, 52.0),
    ];
    dsp[2].min = -60.0; dsp[2].max = 0.0;
    for i in 3..8 { dsp[i].min = -12.0; dsp[i].max = 12.0; }
    vec![
        ("SPD Monitor", "Utama", vec![
            lw("text", "SPD Monitor", "", 10.0, 8.0, 300.0, 28.0),
            lw("value", "Status SPD", "spd.status", 10.0, 44.0, 300.0, 64.0),
            lw("value", "Kontak NO", "spd.no", 10.0, 118.0, 145.0, 52.0),
            lw("value", "Kontak NC", "spd.nc", 165.0, 118.0, 145.0, 52.0),
            lw("clock", "", "time.hhmm", 10.0, 180.0, 145.0, 48.0),
            lw("value", "IP", "wifi.ip", 165.0, 180.0, 145.0, 48.0),
        ]),
        ("Dashboard Sensor", "Sensor", sensor),
        ("Jam + WiFi", "Jam", jam),
        ("Kesehatan Board", "Board", board),
        ("DSP Audio", "DSP", dsp),
    ]
}
fn hex_color(hex: &str) -> Option<egui::Color32> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 { return None; }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}
// Auto-fit teks widget: kecilkan font iteratif sampai lebar terukur
// <= lebar dalam widget; minimum 6px ruang desain (x scale di pemanggil).
fn fit_font_size(base: f32, min: f32, max_w: f32,
                 mut measure: impl FnMut(f32) -> f32) -> f32 {
    // target 94% lebar dalam: margin aman tepi kanan (sama dgn /display+LCD)
    let max_w = max_w * 0.94;
    let mut fs = base.max(min);
    while fs > min && measure(fs) > max_w {
        fs = (fs - 0.5).max(min);
    }
    fs
}
// Ellipsis hanya bila di font minimum pun masih overflow.
fn ellipsize_fit(text: &str, max_w: f32,
                 mut measure: impl FnMut(&str) -> f32) -> String {
    // tanpa faktor 0.94 lagi: fit_font_size sudah memberi margin;
    // ellipsize hanya jalan di font minimum, pakai lebar dalam penuh.
    if measure(text) <= max_w { return text.to_string(); }
    let mut t: String = text.chars().collect();
    while t.chars().count() > 1 && measure(&format!("{t}\u{2026}")) > max_w {
        t.pop();
    }
    format!("{t}\u{2026}")
}

fn color_hex(c: egui::Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}
// Picker warna untuk field hex; kosong = ikut tema (tombol reset).
fn color_field(ui: &mut egui::Ui, label: &str, field: &mut String, fallback: egui::Color32) {
    ui.label(label);
    let mut c = hex_color(field).unwrap_or(fallback);
    if ui.color_edit_button_srgba(&mut c).changed() {
        *field = color_hex(c);
    }
    if field.is_empty() {
        ui.weak("(tema)");
    } else if ui.small_button("reset").clicked() {
        field.clear();
    }
}
// GPIO aman untuk saklar/relay: tanpa USB 19/20, UART 43/44, flash/PSRAM
// 26-32, LCD/touch 10,11,12,13,14,15,21,48, input SPD 17/18, BOOT 0.
const SAFE_GPIOS: &[(i32, &str)] = &[
    (1, "ADC1"), (2, "ADC1"), (3, "strapping/JTAG — hati-hati"),
    (4, "umum relay/LED"), (5, "umum relay/LED"), (6, ""), (7, "touch IRQ opsional"),
    (8, "I2C SDA"), (9, "I2C SCL"), (16, ""), (22, ""), (23, ""), (24, ""),
    (25, ""), (33, "PSRAM octal di varian R8 — hati-hati"),
    (34, "PSRAM octal di varian R8 — hati-hati"),
    (35, "PSRAM octal di varian R8 — hati-hati"),
    (36, "PSRAM octal di varian R8 — hati-hati"),
    (37, "PSRAM octal di varian R8 — hati-hati"),
    (38, ""), (39, ""), (40, ""), (41, ""), (42, ""),
    (45, "strapping — hati-hati"), (46, "strapping — hati-hati"), (47, ""),
];
fn gpio_label(pin: i32) -> String {
    match SAFE_GPIOS.iter().find(|(p, _)| *p == pin) {
        Some((_, note)) if !note.is_empty() => format!("GPIO{pin} — {note}"),
        Some(_) => format!("GPIO{pin}"),
        None => format!("GPIO{pin} (tidak aman — pilih ulang)"),
    }
}
// Dropdown pin aman saja, supaya user tidak salah ketik nomor GPIO.
fn pin_dropdown(ui: &mut egui::Ui, id: &str, pin: &mut i32) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(gpio_label(*pin))
        .width(230.0)
        .show_ui(ui, |ui| {
            for (p, note) in SAFE_GPIOS {
                let text = if note.is_empty() { format!("GPIO{p}") }
                           else { format!("GPIO{p} — {note}") };
                ui.selectable_value(pin, *p, text);
            }
        });
}
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
// Jepit semua widget ke batas 320x240; kembalikan jumlah yang diperbaiki.
fn clamp_layout(screens: &mut [Vec<LayoutWidget>]) -> usize {
    let mut fixed = 0;
    for sc in screens.iter_mut() {
        for w in sc.iter_mut() {
            let (ox, oy, ow, oh) = (w.x, w.y, w.w, w.h);
            w.w = w.w.clamp(10.0, 320.0);
            w.h = w.h.clamp(10.0, 240.0);
            w.x = w.x.clamp(0.0, 320.0 - w.w);
            w.y = w.y.clamp(0.0, 240.0 - w.h);
            if (w.x, w.y, w.w, w.h) != (ox, oy, ow, oh) { fixed += 1; }
        }
    }
    fixed
}
fn screen_id(name: &str, idx: usize) -> String {
    let id: String = name.to_lowercase().chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let id = id.trim_matches('-').to_string();
    if id.is_empty() { format!("screen-{}", idx + 1) } else { id }
}
fn build_layout_json(theme: &str, bg: &str, names: &[String], screens: &[Vec<LayoutWidget>]) -> String {
    let screens_json: Vec<String> = screens.iter().enumerate().map(|(si, widgets)| {
        let ws: Vec<String> = widgets.iter().map(|w| {
            let mut s = format!(
                "{{\"type\":\"{}\",\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"label\":\"{}\",\"bind\":\"{}\"",
                json_escape(&w.kind), w.x as i32, w.y as i32, w.w as i32, w.h as i32,
                json_escape(&w.label), json_escape(&w.bind)
            );
            if w.kind == "gauge" {
                s += &format!(",\"min\":{},\"max\":{}", w.min, w.max);
            }
            if !w.unit.is_empty() {
                s += &format!(",\"unit\":\"{}\"", json_escape(&w.unit));
            }
            if w.font_size > 0 {
                s += &format!(",\"font_size\":{}", w.font_size.clamp(8, 72));
            }
            for (key, val) in [("color", &w.color), ("bg_color", &w.bg_color), ("accent", &w.accent)] {
                if hex_color(val).is_some() {
                    s += &format!(",\"{}\":\"{}\"", key, json_escape(val.trim()));
                }
            }
            if w.kind == "switch" {
                s += &format!(",\"action\":{{\"action\":\"gpio.toggle\",\"pin\":{}}}", w.action_pin);
            }
            if w.kind == "button" && !w.action.is_empty() {
                s += &format!(",\"action\":{{\"action\":\"{}\"", json_escape(&w.action));
                match w.action.as_str() {
                    "screen.goto" => s += &format!(",\"target\":\"{}\"", json_escape(&w.action_target)),
                    "gpio.toggle" => s += &format!(",\"pin\":{}", w.action_pin),
                    "gpio.set" => s += &format!(",\"pin\":{},\"value\":{}", w.action_pin, w.action_value),
                    "mqtt.publish" => s += &format!(
                        ",\"topic\":\"{}\",\"payload\":\"tap\"",
                        json_escape(if w.action_target.is_empty() { "espscope/button" } else { &w.action_target })
                    ),
                    _ => {}
                }
                s += "}";
            }
            s += "}";
            s
        }).collect();
        format!(
            "{{\"id\":\"{}\",\"name\":\"{}\",\"widgets\":[{}]}}",
            json_escape(&screen_id(&names[si], si)),
            json_escape(&names[si]),
            ws.join(",")
        )
    }).collect();
    let bg_json = if hex_color(bg).is_some() {
        format!(",\"bg_color\":\"{}\"", json_escape(bg.trim()))
    } else { String::new() };
    format!(
        "{{\"version\":2,\"theme\":\"{}\"{},\"screens\":[{}],\"automations\":[]}}",
        json_escape(theme), bg_json, screens_json.join(",")
    )
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Clone)]
struct DspState {
    vol: f32, lim: f32, eq: [f32; 5], xo_on: bool, xo_freq: f32,
    delay: f32, delay_rear: f32, upmix: bool, ip: String, wifi_enabled: bool,
    dac_level: [f32; 3], dac_mute: [bool; 3],
}
impl Default for DspState {
    fn default() -> Self { DspState { vol: -6.0, lim: -1.0, eq: [0.0; 5],
        xo_on: false, xo_freq: 120.0, delay: 0.0, delay_rear: 15.0,
        upmix: false, ip: String::new(), wifi_enabled: false, dac_level: [0.0; 3], dac_mute: [false; 3] } }
}
fn json_f32(j: &str, key: &str) -> Option<f32> {
    let pat = format!("\"{key}\":");
    let rest = j.split(&pat).nth(1)?;
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.').collect();
    num.parse().ok()
}
fn dsp_http(ip: &str, method: &str, path: &str, body: &str) -> Result<DspState, String> {
    let addr = format!("{ip}:80");
    let sock: std::net::SocketAddr = addr.parse().ok()
        .or_else(|| std::net::ToSocketAddrs::to_socket_addrs(&addr.as_str()).ok()?.next())
        .ok_or_else(|| format!("alamat tidak valid: {ip}"))?;
    let mut s = TcpStream::connect_timeout(&sock, Duration::from_secs(3))
        .map_err(|e| format!("tidak terhubung ke board DSP {ip}: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let req = if method == "POST" {
        format!("POST {path} HTTP/1.0\r\nHost: {ip}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    } else {
        format!("GET {path} HTTP/1.0\r\nHost: {ip}\r\nConnection: close\r\n\r\n")
    };
    s.write_all(req.as_bytes()).map_err(|e| format!("gagal kirim: {e}"))?;
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    let json = resp.split("\r\n\r\n").nth(1).unwrap_or("");
    if !json.contains("\"vol\"") {
        return Err("respon bukan board DSP (cek IP / firmware DSP)".into());
    }
    let mut st = DspState::default();
    st.vol = json_f32(json, "vol").unwrap_or(st.vol);
    st.lim = json_f32(json, "lim").unwrap_or(st.lim);
    if let Some(eq) = json.split("\"eq\":[").nth(1).and_then(|r| r.split(']').next()) {
        for (i, v) in eq.split(',').enumerate().take(5) {
            st.eq[i] = v.trim().parse().unwrap_or(0.0);
        }
    }
    st.xo_on = json_bool(json, "xo_on");
    st.xo_freq = json_f32(json, "xo_freq").unwrap_or(st.xo_freq);
    st.delay = json_f32(json, "delay").unwrap_or(0.0);
    st.delay_rear = json_f32(json, "delay_rear").unwrap_or(15.0);
    st.upmix = json_num(json, "upmix") == 1;
    st.wifi_enabled = json_bool(json, "wifi_enabled");
    if let Some(v) = json.split("\"dac_level\":[").nth(1).and_then(|r| r.split(']').next()) {
        for (i, x) in v.split(',').enumerate().take(3) {
            st.dac_level[i] = x.trim().parse().unwrap_or(0.0);
        }
    }
    if let Some(v) = json.split("\"dac_mute\":[").nth(1).and_then(|r| r.split(']').next()) {
        for (i, x) in v.split(',').enumerate().take(3) {
            st.dac_mute[i] = x.trim() == "true";
        }
    }
    st.ip = json_str(json, "ip");
    Ok(st)
}

struct App {
    tab: Tab,
    ip: String,
    ip_source: String, // (dari USB)/(mDNS)/(terakhir)/(default)
    ip_dirty: bool,    // user edit manual -> auto-detect tidak menimpa
    ip_detecting: bool,
    polling: Arc<AtomicBool>,
    status: Status,
    rx: mpsc::Receiver<Msg>,
    tx: mpsc::Sender<Msg>,
    ports: Vec<String>,
    port: String,
    log: Vec<String>,
    serial_on: Arc<AtomicBool>,
    flashing: bool,
    project_dir: String,
    env: String,
    board_idx: usize,
    chosen: Vec<usize>,       // index ke COMPONENTS, boleh dobel
    power_idx: usize,
    want_web: bool,
    want_ota: bool,
    want_lcd_layout: bool,
    ssid: String,
    wifi_pass: String,
    ap_list: Vec<(String, i32)>,
    prov_status: String,
    export_status: String,
    textures: std::collections::HashMap<String, egui::TextureHandle>,
    live_usb: bool,          // true=USB serial, false=WiFi HTTP
    live_pin: u8,
    live_pwm: u8,
    live_log: Vec<String>,
    live_auto: bool,
    live_last: std::time::Instant,
    sensor_type: String,
    sensor_pin: u8,
    sensor_auto: bool,
    mqtt_broker: String,
    mqtt_port: String,
    mqtt_topic: String,
    tg_token: String,
    tg_chat: String,
    tg_status: String,
    tg_tpl_status: String,
    tg_tpl_test: String,
    tg_tpl_gpio: String,
    tg_tpl_sensor: String,
    tg_gpio_pin: String,
    tg_sensor_bind: String,
    tg_sensor_op: String,
    tg_sensor_val: String,
    layout_screens: Vec<Vec<LayoutWidget>>,
    layout_screen_names: Vec<String>,
    layout_screen: usize,
    layout_sel: Option<usize>,
    layout_theme: String,
    layout_bg: String,  // warna latar layout "#RRGGBB"; kosong = ikut tema
    layout_status: String,
    layout_live: bool,
    layout_live_last: std::time::Instant,
    layout_live_connected: bool,
    layout_live_msg: String,
    layout_backup: Option<(Vec<Vec<LayoutWidget>>, Vec<String>, String, String)>,
    layout_importing: bool,
    board_name: String,
    board_name_dirty: bool,
    board_name_status: String,
    wx_city: String,
    wx_lat: String,
    wx_lon: String,
    dsp_ip: String,
    dsp: DspState,
    dsp_status: String,
    dsp_busy: bool,
}

impl App {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/ashadebi".into());
        let mut app = App {
            tab: Tab::Monitor,
            ip: load_last_ip().unwrap_or_else(|| "192.168.4.1".into()),
            ip_source: if load_last_ip().is_some() { "(terakhir)".into() } else { "(default)".into() },
            ip_dirty: false,
            ip_detecting: false,
            polling: Arc::new(AtomicBool::new(false)),
            status: Status::default(),
            rx,
            tx,
            ports: Vec::new(),
            port: String::new(),
            log: vec!["SPD Monitor siap. Colok ESP32-S3 ke USB, lalu cek tab Flash & Serial.".into()],
            serial_on: Arc::new(AtomicBool::new(false)),
            flashing: false,
            project_dir: format!("{home}/spd-monitor-esp32"),
            env: "esp32-s3-n8r2".into(),
            board_idx: 0,
            chosen: vec![0], // modul PC817 2ch bawaan
            power_idx: 0,
            want_web: true,
            want_ota: true,
            want_lcd_layout: false,
            ssid: String::new(),
            wifi_pass: String::new(),
            ap_list: Vec::new(),
            prov_status: String::new(),
            export_status: String::new(),
            textures: std::collections::HashMap::new(),
            live_usb: true,
            live_pin: 4,
            live_pwm: 128,
            live_log: Vec::new(),
            live_auto: false,
            live_last: std::time::Instant::now(),
            sensor_type: "DHT22".into(),
            sensor_pin: 4,
            sensor_auto: false,
            mqtt_broker: "broker.hivemq.com".into(),
            mqtt_port: "1883".into(),
            mqtt_topic: "espscope/telemetry".into(),
            tg_token: String::new(),
            tg_chat: String::new(),
            tg_status: String::new(),
            tg_tpl_status: "{panel}\nStatus: {status_lama} -> {status}\nIP: {ip}\nUptime: {uptime}".into(),
            tg_tpl_test: "🔔 {panel}\npesan test dari ESP32\nStatus: {status}\nIP: {ip}".into(),
            tg_tpl_gpio: "💡 Lampu {nilai} (GPIO{pin}) — {panel}".into(),
            tg_tpl_sensor: "🌡 {panel}: sensor {nilai} melewati ambang {ambang}".into(),
            tg_gpio_pin: "-1".into(),
            tg_sensor_bind: "temp".into(),
            tg_sensor_op: ">".into(),
            tg_sensor_val: "30".into(),
            layout_screens: vec![default_layout()],
            layout_screen_names: vec!["Utama".into()],
            layout_screen: 0,
            layout_sel: None,
            layout_theme: "dark".into(),
            layout_bg: String::new(),
            layout_status: String::new(),
            layout_live: false,
            layout_live_last: std::time::Instant::now() - Duration::from_secs(10),
            layout_live_connected: false,
            layout_live_msg: String::new(),
            layout_backup: None,
            layout_importing: false,
            board_name: String::new(),
            board_name_dirty: false,
            board_name_status: String::new(),
            wx_city: "Surabaya".into(),
            wx_lat: "-7.2575".into(),
            wx_lon: "112.7521".into(),
            dsp_ip: "espscope-dsp.local".into(),
            dsp: DspState::default(),
            dsp_status: String::new(),
            dsp_busy: false,
        };
        app.refresh_ports();
        app.start_ip_detect(false); // auto-detect IP board di background
        app
    }



    fn start_ip_detect(&mut self, force: bool) {
        if self.ip_detecting { return; }
        self.ip_detecting = true;
        let tx = self.tx.clone();
        let port = self.port.clone();
        std::thread::spawn(move || {
            let found = detect_board_ip(&port);
            let _ = tx.send(Msg::IpDetected(found, force));
        });
    }

    // Field IP bersama + sumber + tombol deteksi (Monitor/Live/Editor/Alert)
    fn ip_field(&mut self, ui: &mut egui::Ui, width: f32) {
        if ui.add(egui::TextEdit::singleline(&mut self.ip).desired_width(width)).changed() {
            self.ip_dirty = true;
            self.ip_source = "(manual)".into();
        }
        ui.weak(&self.ip_source);
        let label = if self.ip_detecting { "mendeteksi…" } else { "🔍 Deteksi IP board" };
        if ui.add_enabled(!self.ip_detecting, egui::Button::new(label)).clicked() {
            self.start_ip_detect(true);
        }
    }

    fn texture(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.textures.get(name) {
            return Some(t.clone());
        }
        let bytes = asset_bytes(name)?;
        let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let tex = ctx.load_texture(name, color, egui::TextureOptions::LINEAR);
        self.textures.insert(name.to_string(), tex.clone());
        Some(tex)
    }

    fn refresh_ports(&mut self) {
        self.ports.clear();
        if let Ok(rd) = std::fs::read_dir("/dev") {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("ttyACM") || n.starts_with("ttyUSB") {
                    self.ports.push(format!("/dev/{n}"));
                }
            }
        }
        self.ports.sort();
        if self.port.is_empty() || !self.ports.contains(&self.port) {
            self.port = self.ports.first().cloned().unwrap_or_default();
        }
    }

    fn push_log(&mut self, s: String) {
        self.log.push(s);
        if self.log.len() > 600 {
            self.log.drain(0..100);
        }
    }

    fn start_polling(&mut self) {
        if self.polling.load(Ordering::Relaxed) {
            self.polling.store(false, Ordering::Relaxed);
            return;
        }
        self.polling.store(true, Ordering::Relaxed);
        let flag = self.polling.clone();
        let tx = self.tx.clone();
        let ip = self.ip.clone();
        std::thread::spawn(move || {
            while flag.load(Ordering::Relaxed) {
                let st = fetch_status(&ip);
                if tx.send(Msg::Status(st)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    fn toggle_serial(&mut self) {
        if self.serial_on.load(Ordering::Relaxed) {
            self.serial_on.store(false, Ordering::Relaxed);
            self.push_log("serial monitor berhenti".into());
            return;
        }
        if self.port.is_empty() {
            self.push_log("tidak ada port serial — ESP32 belum tercolok?".into());
            return;
        }
        self.serial_on.store(true, Ordering::Relaxed);
        let flag = self.serial_on.clone();
        let tx = self.tx.clone();
        let port = self.port.clone();
        std::thread::spawn(move || {
            let opened = serialport::new(&port, 115200)
                .timeout(Duration::from_millis(500))
                .open();
            match opened {
                Ok(mut p) => {
                    let _ = tx.send(Msg::Log(format!("serial {port} @115200 terbuka")));
                    let mut buf = [0u8; 512];
                    let mut line = String::new();
                    while flag.load(Ordering::Relaxed) {
                        match p.read(&mut buf) {
                            Ok(n) if n > 0 => {
                                line.push_str(&String::from_utf8_lossy(&buf[..n]));
                                while let Some(i) = line.find('\n') {
                                    let l: String = line.drain(..=i).collect();
                                    let _ = tx.send(Msg::Log(l.trim_end().to_string()));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(Msg::Log(format!(
                        "gagal buka {port}: {e} — cek grup dialout: sudo usermod -aG dialout $USER lalu login ulang"
                    )));
                    flag.store(false, Ordering::Relaxed);
                }
            }
        });
    }

    fn serial_cmd(&mut self, cmd: String, wait_secs: u64) {
        if self.port.is_empty() {
            self.prov_status = "Port USB belum terdeteksi — colok ESP32 dulu, klik Refresh.".into();
            return;
        }
        let tx = self.tx.clone();
        let port = self.port.clone();
        self.prov_status = format!("mengirim ke {port} …");
        std::thread::spawn(move || {
            let opened = serialport::new(&port, 115200)
                .timeout(Duration::from_millis(400))
                .open();
            match opened {
                Ok(mut p) => {
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = p.write_all(format!("{cmd}\n").as_bytes());
                    let _ = p.flush();
                    let deadline = std::time::Instant::now() + Duration::from_secs(wait_secs);
                    let mut buf = [0u8; 1024];
                    let mut acc = String::new();
                    let mut aps: Vec<(String, i32)> = Vec::new();
                    while std::time::Instant::now() < deadline {
                        match p.read(&mut buf) {
                            Ok(n) if n > 0 => {
                                acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                                while let Some(i) = acc.find('\n') {
                                    let line: String = acc.drain(..=i).collect();
                                    let line = line.trim().to_string();
                                    if line.is_empty() { continue; }
                                    if let Some(rest) = line.strip_prefix("AP\t") {
                                        let f: Vec<&str> = rest.split('\t').collect();
                                        if f.len() >= 2 {
                                            aps.push((f[0].to_string(), f[1].parse().unwrap_or(0)));
                                        }
                                    } else {
                                        let _ = tx.send(Msg::Log(format!("[USB] {line}")));
                                        let _ = tx.send(Msg::ProvDone(line));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if !aps.is_empty() {
                        aps.sort_by(|a, b| b.1.cmp(&a.1));
                        let _ = tx.send(Msg::ApList(aps));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Msg::ProvDone(format!(
                        "gagal buka {port}: {e} — cek grup dialout / serial monitor masih jalan?"
                    )));
                }
            }
        });
    }


    fn live_cmd(&mut self, serial: String, http_query: String) {
        if self.live_usb {
            self.live_log.push(format!("> {serial}"));
            self.serial_cmd(serial, 2);
        } else {
            let ip = self.ip.clone();
            self.live_log.push(format!("> http://{ip}/api/gpio?{http_query}"));
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let addr = format!("{ip}:80");
                let msg = match addr.parse::<std::net::SocketAddr>() {
                    Ok(sa) => match TcpStream::connect_timeout(&sa, Duration::from_secs(3)) {
                        Ok(mut st) => {
                            let _ = st.set_read_timeout(Some(Duration::from_secs(3)));
                            let req = format!(
                                "GET /api/gpio?{http_query} HTTP/1.0\r\nHost: {ip}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = st.write_all(req.as_bytes());
                            let mut body = String::new();
                            let _ = st.read_to_string(&mut body);
                            body.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string()
                        }
                        Err(e) => format!("gagal konek {ip}: {e}"),
                    },
                    Err(_) => format!("IP tidak valid: {ip}"),
                };
                let _ = tx.send(Msg::ProvDone(msg));
            });
        }
        if self.live_log.len() > 60 {
            self.live_log.drain(0..20);
        }
    }


    // HTTP bebas (method/path/body form) untuk panel Telegram mode WiFi
    fn http_req(&mut self, method: &str, path: &str, body: String) {
        let ip = self.ip.clone();
        let method = method.to_string();
        let path = path.to_string();
        self.live_log.push(format!("> {method} http://{ip}{path}"));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match format!("{ip}:80").parse::<std::net::SocketAddr>() {
                Ok(sa) => match TcpStream::connect_timeout(&sa, Duration::from_secs(3)) {
                    Ok(mut st) => {
                        let _ = st.set_read_timeout(Some(Duration::from_secs(15)));
                        let req = format!(
                            "{method} {path} HTTP/1.0\r\nHost: {ip}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(), body
                        );
                        let _ = st.write_all(req.as_bytes());
                        let mut resp = String::new();
                        let _ = st.read_to_string(&mut resp);
                        resp.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string()
                    }
                    Err(e) => format!("gagal konek {ip}: {e}"),
                },
                Err(_) => format!("IP tidak valid: {ip}"),
            };
            let _ = tx.send(Msg::ProvDone(msg));
        });
    }

    // Simpan nama board: HTTP POST /api/board/name, fallback USB serial
    // BOARDNAME<tab>nama bila HTTP gagal dan port tersedia.
    fn save_board_name(&mut self) {
        let name = self.board_name.trim().to_string();
        if name.is_empty() {
            self.board_name_status = "Nama board tidak boleh kosong.".into();
            return;
        }
        if name.chars().count() > 32 {
            self.board_name_status = "Nama board maks 32 karakter.".into();
            return;
        }
        self.board_name_status = "menyimpan nama board …".into();
        let ip = self.ip.clone();
        let port = self.port.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let body = format!("name={}", urlencode(&name));
            let http_res: Result<String, String> = (|| {
                let sa: std::net::SocketAddr = format!("{ip}:80").parse()
                    .map_err(|_| format!("IP tidak valid: {ip}"))?;
                let mut st = TcpStream::connect_timeout(&sa, Duration::from_secs(3))
                    .map_err(|e| format!("gagal konek {ip}: {e}"))?;
                let _ = st.set_read_timeout(Some(Duration::from_secs(5)));
                let req = format!(
                    "POST /api/board/name HTTP/1.0\r\nHost: {ip}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(), body);
                st.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
                let mut resp = String::new();
                let _ = st.read_to_string(&mut resp);
                let json = resp.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_string();
                if json.contains("\"ok\":true") {
                    let n = json_str(&json, "name");
                    Ok(if n.is_empty() { name.clone() } else { n })
                } else {
                    let e = json_str(&json, "error");
                    Err(if e.is_empty() { format!("respon board: {json}") } else { e })
                }
            })();
            let res = match http_res {
                Ok(n) => Ok(n),
                Err(http_err) => {
                    // fallback USB serial
                    if port.is_empty() {
                        Err(http_err)
                    } else {
                        match serialport::new(&port, 115200)
                            .timeout(Duration::from_millis(400)).open() {
                            Ok(mut sp) => {
                                std::thread::sleep(Duration::from_millis(300));
                                let clean = name.replace('\t', " ").replace('\n', " ");
                                let _ = sp.write_all(format!("BOARDNAME\t{clean}\n").as_bytes());
                                let _ = sp.flush();
                                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                                let mut acc = String::new();
                                let mut buf = [0u8; 512];
                                let mut out = Err(format!("{http_err}; USB: tidak ada balasan"));
                                while std::time::Instant::now() < deadline {
                                    match sp.read(&mut buf) {
                                        Ok(n) if n > 0 => {
                                            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                                            if acc.contains("OK BOARDNAME") { out = Ok(name.clone()); break; }
                                            if acc.contains("ERR BOARDNAME") {
                                                out = Err(acc.lines().find(|l| l.contains("ERR BOARDNAME"))
                                                    .unwrap_or("ERR BOARDNAME").trim().to_string());
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                out
                            }
                            Err(e) => Err(format!("{http_err}; USB gagal buka {port}: {e}")),
                        }
                    }
                }
            };
            let _ = tx.send(Msg::BoardNameResult(res));
        });
    }

    fn board_name_form(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Nama board:");
            if ui.add(egui::TextEdit::singleline(&mut self.board_name)
                .desired_width(220.0)
                .hint_text("mis. Panel Gudang / Pompa Timur")).changed() {
                self.board_name_dirty = true;
            }
            if ui.button("Simpan nama ke board").clicked() {
                self.save_board_name();
            }
            ui.weak(format!("{}/32", self.board_name.trim().chars().count()));
        });
        ui.weak("Nama ini muncul di alert Telegram, dashboard, dan Display Mode — biar ketahuan alert dari board mana.");
        if !self.board_name_status.is_empty() {
            ui.monospace(&self.board_name_status);
        }
    }

    fn run_pio(&mut self, upload: bool) {
        if self.flashing {
            return;
        }
        self.flashing = true;
        let tx = self.tx.clone();
        let dir = self.project_dir.clone();
        let port = self.port.clone();
        let env = self.env.clone();
        std::thread::spawn(move || {
            let mut cmd = format!("cd '{dir}' && .venv/bin/pio run -e {env}");
            if upload {
                cmd.push_str(" -t upload");
                if !port.is_empty() {
                    cmd.push_str(&format!(" --upload-port '{port}'"));
                }
            }
            let _ = tx.send(Msg::Log(format!("$ {cmd}")));
            let child = Command::new("bash")
                .arg("-lc")
                .arg(&cmd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            match child {
                Ok(mut c) => {
                    let mut handles = Vec::new();
                    if let Some(out) = c.stdout.take() {
                        let t = tx.clone();
                        handles.push(std::thread::spawn(move || {
                            for l in BufReader::new(out).lines().map_while(Result::ok) {
                                let _ = t.send(Msg::Log(l));
                            }
                        }));
                    }
                    if let Some(err) = c.stderr.take() {
                        let t = tx.clone();
                        handles.push(std::thread::spawn(move || {
                            for l in BufReader::new(err).lines().map_while(Result::ok) {
                                let _ = t.send(Msg::Log(l));
                            }
                        }));
                    }
                    let ok = c.wait().map(|s| s.success()).unwrap_or(false);
                    for h in handles {
                        let _ = h.join();
                    }
                    let _ = tx.send(Msg::FlashDone(ok));
                }
                Err(e) => {
                    let _ = tx.send(Msg::Log(format!("gagal menjalankan pio: {e}")));
                    let _ = tx.send(Msg::FlashDone(false));
                }
            }
        });
    }
}

fn json_str(j: &str, key: &str) -> String {
    let pat = format!("\"{key}\":\"");
    if let Some(i) = j.find(&pat) {
        let rest = &j[i + pat.len()..];
        if let Some(e) = rest.find('"') {
            return rest[..e].to_string();
        }
    }
    String::new()
}

fn json_bool(j: &str, key: &str) -> bool {
    j.contains(&format!("\"{key}\":true"))
}

fn json_num(j: &str, key: &str) -> i64 {
    let pat = format!("\"{key}\":");
    if let Some(i) = j.find(&pat) {
        let rest: String = j[i + pat.len()..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        return rest.parse().unwrap_or(0);
    }
    0
}


// ---- Auto-detect IP board: USB serial -> mDNS -> terakhir -> default ----
fn last_ip_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/ashadebi".into());
    std::path::PathBuf::from(home).join(".config/espscope/last_ip")
}
fn load_last_ip() -> Option<String> {
    let v = std::fs::read_to_string(last_ip_path()).ok()?;
    let v = v.trim().to_string();
    if v.parse::<std::net::Ipv4Addr>().is_ok() { Some(v) } else { None }
}
fn save_last_ip(ip: &str) {
    if ip.parse::<std::net::Ipv4Addr>().is_err() { return; }
    let path = last_ip_path();
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::write(path, ip);
}

fn detect_ip_serial(port: &str) -> Option<String> {
    let mut ports: Vec<String> = Vec::new();
    if !port.is_empty() { ports.push(port.to_string()); }
    if let Ok(rd) = std::fs::read_dir("/dev") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("ttyACM") || n.starts_with("ttyUSB") {
                let p = format!("/dev/{n}");
                if !ports.contains(&p) { ports.push(p); }
            }
        }
    }
    ports.sort();
    for p in ports {
        let Ok(mut sp) = serialport::new(&p, 115200)
            .timeout(Duration::from_millis(400)).open() else { continue };
        std::thread::sleep(Duration::from_millis(300));
        if sp.write_all(b"STATUS\n").is_err() { continue; }
        let _ = sp.flush();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut acc = String::new();
        let mut buf = [0u8; 1024];
        while std::time::Instant::now() < deadline {
            match sp.read(&mut buf) {
                Ok(n) if n > 0 => {
                    acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if acc.contains("\"ip\"") {
                        let ip = json_str(&acc, "ip");
                        if ip.parse::<std::net::Ipv4Addr>().is_ok() { return Some(ip); }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn detect_board_ip(port: &str) -> Option<(String, String)> {
    // 1) USB serial STATUS
    if let Some(ip) = detect_ip_serial(port) {
        let label = if ip == "192.168.4.1" { "(dari USB · AP)" } else { "(dari USB)" };
        return Some((ip, label.into()));
    }
    // 2) mDNS espscope.local (resolusi sistem/avahi), verifikasi /api/status
    if let Ok(mut addrs) = std::net::ToSocketAddrs::to_socket_addrs(&"espscope.local:80") {
        if let Some(sa) = addrs.next() {
            let ip = sa.ip().to_string();
            let st = fetch_status(&ip);
            if st.ok && !st.panel.is_empty() {
                return Some((ip, "(mDNS)".into()));
            }
        }
    }
    // 3) IP terakhir yang berhasil
    if let Some(ip) = load_last_ip() {
        return Some((ip, "(terakhir)".into()));
    }
    None // caller tetap pakai default 192.168.4.1 (fallback)
}

fn fetch_status(ip: &str) -> Status {
    let mut st = Status::default();
    let addr = format!("{ip}:80");
    let sock: std::net::SocketAddr = match addr.parse() {
        Ok(a) => a,
        Err(_) => {
            // coba resolusi hostname
            match std::net::ToSocketAddrs::to_socket_addrs(&addr.as_str())
                .ok()
                .and_then(|mut i| i.next())
            {
                Some(a) => a,
                None => {
                    st.err = format!("alamat tidak valid: {ip}");
                    return st;
                }
            }
        }
    };
    match TcpStream::connect_timeout(&sock, Duration::from_secs(3)) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
            let req = format!(
                "GET /api/status HTTP/1.0\r\nHost: {ip}\r\nConnection: close\r\n\r\n"
            );
            if s.write_all(req.as_bytes()).is_err() {
                st.err = "gagal kirim request".into();
                return st;
            }
            let mut body = String::new();
            let _ = s.read_to_string(&mut body);
            let json = body.split("\r\n\r\n").nth(1).unwrap_or("");
            if json.contains("\"status\"") {
                st.panel = json_str(json, "panel");
                st.status = json_str(json, "status");
                st.no_closed = json_bool(json, "no_closed");
                st.nc_closed = json_bool(json, "nc_closed");
                st.uptime = json_str(json, "uptime");
                st.wifi = json_str(json, "wifi");
                st.ip = json_str(json, "ip");
                st.rssi = json_num(json, "rssi");
                if let Some(g) = json.split("\"gpio\":{").nth(1) {
                    if let Some(map) = g.split('}').next() {
                        for pair in map.split(',') {
                            let mut it = pair.split(':');
                            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                                if let Ok(pin) = k.trim().trim_matches('"').parse::<i32>() {
                                    st.gpio.push((pin, v.trim() == "1"));
                                }
                            }
                        }
                    }
                }
                st.ok = true;
            } else {
                st.err = "respon bukan SPD Monitor (cek IP / firmware)".into();
            }
        }
        Err(e) => st.err = format!("tidak terhubung ke {ip}: {e}"),
    }
    st
}


fn asset_for(comp_id: &str) -> &'static str {
    match comp_id {
        "pc817-2ch" | "pc817-1ch" => "opto",
        "relay-1ch" | "relay-2ch" | "relay-4ch" => "relay",
        "hcsr04" => "hcsr04",
        "dht22" | "dht11" => "dht22",
        "lcd-ili9341" | "lcd-st7789" | "lcd1602" | "tm1637" => "lcd",
        "oled" => "oled",
        "pir" => "pir",
        "servo" => "servo",
        "bme280" | "sht31" | "mpu6050" | "bh1750" | "ina219" => "bme280",
        "ds18b20" => "ds18b20",
        "soil" => "soil",
        "gps" | "sim800" => "gps",
        "rs485" | "pzem" | "eth-w5500" => "rs485",
        "sdcard" => "sdcard",
        "rtc" => "rtc",
        "rc522" => "rc522",
        "mq" => "mq",
        "ssr" => "ssr",
        "neopixel" => "neopixel",
        "encoder" => "encoder",
        "button" | "buzzer" => "button",
        "float" => "float",
        "ldr" => "ldr",
        "rain" => "rain",
        "acs712" => "acs712",
        "mosfet" => "buck",
        // Audio DSP: belum ada foto realistis — fallback kotak nama (tanpa fabrikasi foto)
        "dfplayer" | "dac-pcm5102" | "adc-pcm1808" | "codec-pcm3168"
        | "amp-max98357a" | "codec-es8388" => "dfplayer",
        _ => "bme280",
    }
}

fn asset_bytes(name: &str) -> Option<Vec<u8>> {
    let b64: &str = match name {
        "board-esp32s3" => include_str!("../assets/board-esp32s3.jpg.b64"),
        "relay" => include_str!("../assets/relay.jpg.b64"),
        "hcsr04" => include_str!("../assets/hcsr04.jpg.b64"),
        "dht22" => include_str!("../assets/dht22.jpg.b64"),
        "lcd" => include_str!("../assets/lcd.jpg.b64"),
        "oled" => include_str!("../assets/oled.jpg.b64"),
        "buck" => include_str!("../assets/buck.jpg.b64"),
        "pir" => include_str!("../assets/pir.jpg.b64"),
        "servo" => include_str!("../assets/servo.jpg.b64"),
        "bme280" => include_str!("../assets/bme280.jpg.b64"),
        "ds18b20" => include_str!("../assets/ds18b20.jpg.b64"),
        "soil" => include_str!("../assets/soil.jpg.b64"),
        "gps" => include_str!("../assets/gps.jpg.b64"),
        "rs485" => include_str!("../assets/rs485.jpg.b64"),
        "sdcard" => include_str!("../assets/sdcard.jpg.b64"),
        "rtc" => include_str!("../assets/rtc.jpg.b64"),
        "rc522" => include_str!("../assets/rc522.jpg.b64"),
        "mq" => include_str!("../assets/mq.jpg.b64"),
        "opto" => include_str!("../assets/opto.jpg.b64"),
        "ssr" => include_str!("../assets/ssr.jpg.b64"),
        "neopixel" => include_str!("../assets/neopixel.jpg.b64"),
        "encoder" => include_str!("../assets/encoder.jpg.b64"),
        "button" => include_str!("../assets/button.jpg.b64"),
        "float" => include_str!("../assets/float.jpg.b64"),
        "ldr" => include_str!("../assets/ldr.jpg.b64"),
        "rain" => include_str!("../assets/rain.jpg.b64"),
        "acs712" => include_str!("../assets/acs712.jpg.b64"),
        _ => return None,
    };
    base64_decode(b64)
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 { return None; }
        let mut acc: u32 = 0;
        let mut n = 0;
        for &c in chunk {
            if c == b'=' { break; }
            acc = (acc << 6) | val(c)?;
            n += 1;
        }
        acc <<= 6 * (4 - n);
        out.push((acc >> 16) as u8);
        if n > 2 { out.push((acc >> 8) as u8); }
        if n > 3 { out.push(acc as u8); }
    }
    Some(out)
}


fn download_mode_note(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new("📥 Cara masuk Download Mode (untuk flash firmware)")
        .default_open(true)
        .show(ui, |ui| {
            ui.label("Download mode = mode khusus agar ESP32 mau menerima firmware baru lewat USB. Lakukan ini kalau flash gagal / port tidak merespons:");
            ui.label("1. Sambungkan ESP32 ke laptop pakai kabel USB data (bukan kabel charge saja).");
            ui.label("2. Tekan dan TAHAN tombol BOOT di board (jangan dilepas dulu).");
            ui.label("3. Sambil BOOT ditahan, tekan-lepas tombol RST / EN sekali (seperti klik).");
            ui.label("4. Lepas tombol BOOT. Board sekarang di download mode, siap di-flash.");
            ui.label("5. Klik tombol Flash di tab Flash & Serial.");
            ui.add_space(4.0);
            ui.strong("Keluar dari download mode (menjalankan firmware):");
            ui.label("• Tekan-lepas tombol RST / EN sekali TANPA menahan BOOT, atau cabut-colok kabel USB.");
            ui.label("• Kalau serial monitor menampilkan 'waiting for download', board masih di download mode — reset normal seperti di atas.");
            ui.add_space(4.0);
            ui.weak("Catatan: port USB bisa hilang-muncul sesaat saat board reset, itu normal. Kalau port tidak muncul sama sekali, ganti kabel USB / port USB lain.");
        });
}

fn status_color(s: &str) -> egui::Color32 {
    match s {
        "SEHAT" => egui::Color32::from_rgb(74, 222, 128),
        "RUSAK" => egui::Color32::from_rgb(248, 113, 113),
        "PUTUS" => egui::Color32::from_rgb(251, 191, 36),
        _ => egui::Color32::from_rgb(244, 114, 182),
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s) => {
                    if s.ok && !s.ip.is_empty() {
                        save_last_ip(&s.ip);
                        if !self.ip_dirty && self.ip != s.ip {
                            self.ip = s.ip.clone();
                            self.ip_source = "(dari board)".into();
                        }
                    }
                    if s.ok && !s.panel.is_empty() && !self.board_name_dirty {
                        self.board_name = s.panel.clone();
                    }
                    self.status = s;
                }
                Msg::BoardNameResult(res) => {
                    match res {
                        Ok(name) => {
                            self.board_name = name.clone();
                            self.board_name_dirty = false;
                            self.status.panel = name.clone();
                            self.board_name_status = format!("Nama board tersimpan: {name}");
                        }
                        Err(e) => self.board_name_status = format!("Gagal simpan nama board: {e}"),
                    }
                }
                Msg::IpDetected(found, force) => {
                    self.ip_detecting = false;
                    match found {
                        Some((ip, source)) => {
                            if force || !self.ip_dirty {
                                self.ip = ip.clone();
                                self.ip_source = source.clone();
                                self.ip_dirty = false;
                                save_last_ip(&ip);
                                self.push_log(format!("IP board terdeteksi: {ip} {source}"));
                            }
                        }
                        None => self.push_log(
                            "IP board tidak terdeteksi (USB/mDNS/terakhir) — pakai nilai sekarang/default 192.168.4.1.".into()),
                    }
                }
                Msg::Log(l) => self.push_log(l),
                Msg::ApList(aps) => {
                    self.prov_status = format!("{} jaringan WiFi ketemu, pilih SSID di bawah.", aps.len());
                    self.ap_list = aps;
                }
                Msg::ProvDone(line) => {
                    self.prov_status = line;
                }
                Msg::LayoutPoll(s) => {
                    self.layout_live_connected = s.ok;
                    if s.ok {
                        for screen in self.layout_screens.iter_mut() {
                            for w in screen.iter_mut() {
                                if w.kind == "switch" {
                                    if let Some((_, on)) = s.gpio.iter().find(|(p, _)| *p == w.action_pin) {
                                        w.switch_on = *on;
                                    }
                                }
                            }
                        }
                        if self.layout_live_msg.starts_with("tidak terhubung")
                            || self.layout_live_msg.starts_with("alamat")
                            || self.layout_live_msg.starts_with("respon") {
                            self.layout_live_msg.clear();
                        }
                        if !s.panel.is_empty() && !self.board_name_dirty {
                            self.board_name = s.panel.clone();
                        }
                        self.status = s;
                    } else if !s.err.is_empty() {
                        self.layout_live_msg = s.err.clone();
                    }
                }
                Msg::LayoutLiveResult(pin, state, msg) => {
                    if let Some(on) = state {
                        for screen in self.layout_screens.iter_mut() {
                            for w in screen.iter_mut() {
                                if w.kind == "switch" && w.action_pin == pin {
                                    w.switch_on = on;
                                }
                            }
                        }
                        self.layout_live_connected = true;
                    }
                    self.layout_live_msg = msg;
                    self.layout_live_last = std::time::Instant::now() - Duration::from_secs(10);
                }
                Msg::LayoutImported(res) => {
                    self.layout_importing = false;
                    match res {
                        Ok(imp) => {
                            self.layout_backup = Some((
                                self.layout_screens.clone(),
                                self.layout_screen_names.clone(),
                                self.layout_theme.clone(),
                                self.layout_bg.clone(),
                            ));
                            let nw: usize = imp.screens.iter().map(|w| w.len()).sum();
                            self.layout_screens = imp.screens;
                            self.layout_screen_names = imp.names;
                            self.layout_theme = imp.theme;
                            self.layout_bg = imp.bg;
                            self.layout_screen = 0;
                            self.layout_sel = None;
                            self.layout_status = format!(
                                "layout dari board dimuat: {} screen, {} widget{}",
                                self.layout_screens.len(), nw,
                                if imp.warnings > 0 { format!(" ({} widget tak dikenal jadi teks)", imp.warnings) } else { String::new() }
                            );
                        }
                        Err(e) => self.layout_status = format!("gagal ambil layout dari board: {e}"),
                    }
                }
                Msg::DspResult(res) => {
                    self.dsp_busy = false;
                    match res {
                        Ok(st) => {
                            self.dsp_status = format!(
                                "terhubung ke board DSP {} — mode {}, volume {:.1} dB",
                                st.ip, if st.upmix { "5.1" } else { "stereo" }, st.vol);
                            self.dsp = st;
                        }
                        Err(e) => self.dsp_status = format!("Gagal: {e}"),
                    }
                }
                Msg::FlashDone(ok) => {
                    self.flashing = false;
                    self.push_log(if ok {
                        "=== selesai: SUKSES ===".into()
                    } else {
                        "=== selesai: GAGAL (lihat log di atas) ===".into()
                    });
                    self.refresh_ports();
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(300));

        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("ESPScope");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Monitor, "Monitor");
                ui.selectable_value(&mut self.tab, Tab::Live, "Live Control");
                ui.selectable_value(&mut self.tab, Tab::Editor, "Layout Editor");
                ui.selectable_value(&mut self.tab, Tab::Desain, "Automatic Design");
                ui.selectable_value(&mut self.tab, Tab::Provisioning, "WiFi Provisioning");
                ui.selectable_value(&mut self.tab, Tab::Flash, "Flash & Serial");
                ui.selectable_value(&mut self.tab, Tab::Wiring, "Wiring");
                ui.selectable_value(&mut self.tab, Tab::Alert, "Alert");
                ui.selectable_value(&mut self.tab, Tab::Dsp, "DSP Audio");
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Monitor => {
                ui.horizontal(|ui| {
                    ui.label("IP ESP32:");
                    self.ip_field(ui, 140.0);
                    let label = if self.polling.load(Ordering::Relaxed) {
                        "Berhenti"
                    } else {
                        "Pantau"
                    };
                    if ui.button(label).clicked() {
                        self.start_polling();
                    }
                });
                self.board_name_form(ui);
                ui.horizontal(|ui| {
                    if ui.button("🖥 Buka Display Mode (TV/HDMI)").clicked() {
                        let url = format!("http://{}/display", self.ip.trim());
                        let _ = Command::new("xdg-open").arg(&url).spawn();
                    }
                    ui.label(format!(
                        "Di TV/monitor buka browser ke: http://{}/display",
                        self.ip.trim()
                    ));
                });
                ui.add_space(12.0);
                if self.status.ok {
                    let s = &self.status;
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(&s.panel).size(16.0).weak());
                        ui.label(
                            egui::RichText::new(&s.status)
                                .size(56.0)
                                .strong()
                                .color(status_color(&s.status)),
                        );
                    });
                    ui.add_space(8.0);
                    egui::Grid::new("st").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        ui.label("Kontak NO (GPIO18)");
                        ui.strong(if s.no_closed { "TERTUTUP" } else { "terbuka" });
                        ui.end_row();
                        ui.label("Kontak NC (GPIO17)");
                        ui.strong(if s.nc_closed { "TERTUTUP" } else { "terbuka" });
                        ui.end_row();
                        ui.label("WiFi / IP");
                        ui.strong(format!("{} / {} ({} dBm)", s.wifi, s.ip, s.rssi));
                        ui.end_row();
                        ui.label("Uptime");
                        ui.strong(&s.uptime);
                        ui.end_row();
                    });
                } else if !self.status.err.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(251, 191, 36), &self.status.err);
                    ui.label("Pastikan ESP32 sudah ter-flash dan laptop tersambung ke AP SPD-Monitor atau WiFi yang sama.");
                } else {
                    ui.label("Klik Pantau untuk mulai membaca status dari ESP32.");
                }
                ui.add_space(16.0);
                ui.separator();
                download_mode_note(ui);
            }
            Tab::Live => {
              egui::ScrollArea::vertical().id_salt("live-page").auto_shrink([false,false]).show(ui, |ui| {
                ui.heading("Live Control — interaksi langsung dengan ESP32");
                ui.label("Pilih koneksi, pilih port GPIO yang mau dipakai, lalu kendalikan langsung: mode pin, tombol ON/OFF, PWM, baca input/analog.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Koneksi:");
                    ui.selectable_value(&mut self.live_usb, true, "USB serial");
                    ui.selectable_value(&mut self.live_usb, false, "WiFi (HTTP)");
                    if self.live_usb {
                        ui.label("Port:");
                        egui::ComboBox::from_id_salt("live-port")
                            .selected_text(if self.port.is_empty() { "(tidak ada)" } else { &self.port })
                            .show_ui(ui, |ui| {
                                for p in self.ports.clone() {
                                    ui.selectable_value(&mut self.port, p.clone(), p);
                                }
                            });
                        if ui.button("Refresh").clicked() {
                            self.refresh_ports();
                        }
                    } else {
                        ui.label("IP ESP32:");
                        self.ip_field(ui, 140.0);
                    }
                    if ui.button("PING board").clicked() {
                        self.live_cmd("PING".into(), "pin=4&mode=in".into());
                    }
                });
                ui.add_space(8.0);
                ui.strong(format!("Pilih port GPIO (board {}):", BOARDS[self.board_idx].name));
                ui.horizontal_wrapped(|ui| {
                    for &pin in BOARDS[self.board_idx].gpio {
                        let label = format!("GPIO{pin}");
                        if ui
                            .selectable_label(self.live_pin == pin, label)
                            .clicked()
                        {
                            self.live_pin = pin;
                        }
                    }
                });
                ui.weak(format!("Pin cadangan jangan dipakai: {}", BOARDS[self.board_idx].reserved));
                ui.add_space(10.0);
                let pin = self.live_pin;
                ui.horizontal(|ui| {
                    ui.strong(format!("GPIO{pin} mode:"));
                    if ui.button("INPUT").clicked() {
                        self.live_cmd(format!("PINMODE {pin} IN"), format!("pin={pin}&mode=in"));
                    }
                    if ui.button("INPUT_PULLUP").clicked() {
                        self.live_cmd(format!("PINMODE {pin} PULLUP"), format!("pin={pin}&mode=pullup"));
                    }
                    if ui.button("OUTPUT").clicked() {
                        self.live_cmd(format!("PINMODE {pin} OUT"), format!("pin={pin}&mode=out"));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong("Output digital:");
                    if ui.add(egui::Button::new("🟢 ON (HIGH)").min_size(egui::vec2(130.0, 36.0))).clicked() {
                        self.live_cmd(format!("WRITE {pin} 1"), format!("pin={pin}&value=1"));
                    }
                    if ui.add(egui::Button::new("⚫ OFF (LOW)").min_size(egui::vec2(130.0, 36.0))).clicked() {
                        self.live_cmd(format!("WRITE {pin} 0"), format!("pin={pin}&value=0"));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong("PWM:");
                    ui.add(egui::Slider::new(&mut self.live_pwm, 0..=255).text("duty"));
                    if ui.button("Terapkan PWM").clicked() {
                        let d = self.live_pwm;
                        self.live_cmd(format!("PWM {pin} {d}"), format!("pin={pin}&pwm={d}"));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong("Baca:");
                    if ui.button("Baca digital").clicked() {
                        self.live_cmd(format!("READ {pin}"), format!("pin={pin}&mode=in"));
                    }
                    if ui.button("Baca analog (ADC)").clicked() {
                        self.live_cmd(format!("ADC {pin}"), format!("pin={pin}&adc=1"));
                    }
                    ui.checkbox(&mut self.live_auto, "Baca digital otomatis tiap 1 detik");
                });
                if self.live_auto && self.live_last.elapsed() > Duration::from_secs(1) {
                    self.live_last = std::time::Instant::now();
                    self.live_cmd(format!("READ {pin}"), format!("pin={pin}&mode=in"));
                }
                ui.add_space(8.0);
                ui.separator();
                ui.strong("Hasil / log:");
                if !self.prov_status.is_empty() {
                    ui.monospace(&self.prov_status);
                }
                egui::ScrollArea::vertical()
                    .id_salt("live-log")
                    .max_height(220.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for l in &self.live_log {
                            ui.monospace(l);
                        }
                        for l in self.log.iter().rev().take(12).rev() {
                            ui.monospace(l);
                        }
                    });

                ui.add_space(12.0);
                ui.separator();
                ui.heading("🌡 Sensor langsung");
                ui.horizontal(|ui| {
                    ui.label("Jenis sensor:");
                    egui::ComboBox::from_id_salt("sensor-type")
                        .selected_text(self.sensor_type.clone())
                        .show_ui(ui, |ui| {
                            for t in ["DHT22", "DHT11", "DS18B20", "BME280"] {
                                ui.selectable_value(&mut self.sensor_type, t.into(), t);
                            }
                        });
                    ui.label("Pin data:");
                    egui::ComboBox::from_id_salt("sensor-pin")
                        .selected_text(format!("GPIO{}", self.sensor_pin))
                        .show_ui(ui, |ui| {
                            for &pin in BOARDS[self.board_idx].gpio {
                                ui.selectable_value(&mut self.sensor_pin, pin, format!("GPIO{pin}"));
                            }
                        });
                    if ui.button("Set sensor").clicked() {
                        let (t, sp) = (self.sensor_type.clone(), self.sensor_pin);
                        self.live_cmd(
                            format!("SENSOR {t} {sp}"),
                            format!("pin={sp}&mode=in"),
                        );
                    }
                    if ui.button("Baca sensor").clicked() {
                        let (t, sp) = (self.sensor_type.clone(), self.sensor_pin);
                        self.live_cmd(
                            "SENSOR READ".into(),
                            format!("pin={sp}&mode=in"),
                        );
                        let _ = t;
                    }
                    ui.checkbox(&mut self.sensor_auto, "Otomatis tiap 2 detik");
                });
                ui.weak("DHT22/DHT11: DATA ke pin pilihan + pull-up 10k ke 3V3. DS18B20: DQ + pull-up 4.7k. BME280: I2C SDA GPIO8 SCL GPIO9 (pin data diabaikan). Nilai tampil di log hasil di bawah (SENSOR {temp_c, humidity, pressure_hpa}).");
                if self.sensor_auto && self.live_last.elapsed() > Duration::from_secs(2) {
                    self.live_last = std::time::Instant::now();
                    self.live_cmd("SENSOR READ".into(), "pin=4&mode=in".into());
                }

                ui.add_space(12.0);
                ui.separator();
                ui.heading("🖥 Preview tampilan LCD 320×240");
                ui.weak("Perkiraan tampilan di LCD (layout bawaan). Nilai mengikuti status terakhir yang terbaca.");
                {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(400.0, 300.0),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 8.0, egui::Color32::from_rgb(15, 23, 42));
                    painter.rect_stroke(rect, 8.0, egui::Stroke::new(3.0, egui::Color32::from_rgb(51, 65, 85)));
                    let st = if self.status.ok { self.status.status.clone() } else { "SEHAT".into() };
                    let panel = if self.status.ok { self.status.panel.clone() } else { "Panel".into() };
                    painter.text(egui::pos2(rect.center().x, rect.top() + 36.0),
                        egui::Align2::CENTER_CENTER, panel,
                        egui::FontId::proportional(20.0), egui::Color32::from_rgb(148, 163, 184));
                    painter.text(egui::pos2(rect.center().x, rect.top() + 110.0),
                        egui::Align2::CENTER_CENTER, &st,
                        egui::FontId::proportional(52.0), status_color(&st));
                    let sensor_line = self.log.iter().rev()
                        .find(|l| l.contains("SENSOR {"))
                        .map(|l| l.clone())
                        .unwrap_or_else(|| "sensor: -- °C".into());
                    painter.text(egui::pos2(rect.center().x, rect.top() + 180.0),
                        egui::Align2::CENTER_CENTER, sensor_line.chars().take(52).collect::<String>(),
                        egui::FontId::proportional(14.0), egui::Color32::WHITE);
                    painter.text(egui::pos2(rect.center().x, rect.bottom() - 34.0),
                        egui::Align2::CENTER_CENTER,
                        format!("IP {} · {} dBm", if self.status.ok { &self.status.ip } else { "192.168.4.1" }, self.status.rssi),
                        egui::FontId::proportional(14.0), egui::Color32::from_rgb(148, 163, 184));
                }

                ui.add_space(12.0);
                ui.separator();
                ui.heading("📡 MQTT — data yang dikirim ke broker");
                ui.horizontal(|ui| {
                    ui.label("Broker:");
                    ui.add(egui::TextEdit::singleline(&mut self.mqtt_broker).desired_width(200.0));
                    ui.label("Port:");
                    ui.add(egui::TextEdit::singleline(&mut self.mqtt_port).desired_width(60.0));
                    ui.label("Topic:");
                    ui.add(egui::TextEdit::singleline(&mut self.mqtt_topic).desired_width(200.0));
                });
                ui.horizontal(|ui| {
                    if ui.button("Simpan setting MQTT ke board").clicked() {
                        let cmd = format!("MQTT {} {} {}", self.mqtt_broker, self.mqtt_port, self.mqtt_topic);
                        self.live_cmd(cmd, "pin=4&mode=in".into());
                    }
                    if ui.button("Preview payload").clicked() {
                        self.live_cmd("MQTTPREVIEW".into(), "pin=4&mode=in".into());
                    }
                    if ui.button("Publish sekarang").clicked() {
                        self.live_cmd("MQTTPUB".into(), "pin=4&mode=in".into());
                    }
                });
                ui.weak(format!(
                    "Contoh payload ke topic {}:\n{{\"panel\":\"...\",\"status\":\"{}\",\"no_closed\":false,\"nc_closed\":true,\"sensor\":{{\"type\":\"{}\",\"temp_c\":28.4,\"humidity\":65.0}},\"ip\":\"...\",\"rssi\":-55,\"uptime_s\":1234}}",
                    self.mqtt_topic,
                    if self.status.ok { &self.status.status } else { "SEHAT" },
                    self.sensor_type
                ));
                ui.weak("Preview asli dari board tampil di log hasil (MQTTPREVIEW ...). Publish butuh WiFi board sudah konek ke internet/LAN broker.");
                ui.add_space(8.0);

                ui.weak("Contoh: LED/resistor di GPIO4 -> OUTPUT -> ON/OFF. Button ke GND -> INPUT_PULLUP -> Baca digital (ditekan=0). Potensio di pin ADC1 -> Baca analog.");
                });
            }
            Tab::Editor => {
              egui::ScrollArea::vertical().id_salt("editor-page").auto_shrink([false,false]).show(ui, |ui| {
                ui.heading("Layout Editor ala MicroGUI — LCD 320×240");
                ui.label("Tambah widget, geser (drag) di kanvas, atur label/binding/ukuran, lalu kirim ke board. Firmware LCD menerima POST /layout dan menyimpannya.");
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.layout_live, "🔴 Kontrol langsung (live)").changed() {
                        self.layout_live_last = std::time::Instant::now() - Duration::from_secs(10);
                        self.layout_live_msg = if self.layout_live {
                            "menghubungi board …".into()
                        } else { String::new() };
                    }
                    ui.label("IP board:");
                    self.ip_field(ui, 130.0);
                    if self.layout_live {
                        if self.layout_live_connected {
                            ui.colored_label(egui::Color32::from_rgb(74, 222, 128), "● terhubung");
                        } else {
                            ui.colored_label(egui::Color32::from_rgb(248, 113, 113), "○ belum terhubung");
                        }
                    }
                    if !self.layout_live_msg.is_empty() {
                        ui.monospace(&self.layout_live_msg);
                    }
                });
                ui.weak("Kontrol langsung: klik (bukan drag) switch/tombol GPIO di kanvas langsung menggerakkan relay board. Butuh board di WiFi yang sama + IP benar. Layout tidak perlu dikirim dulu untuk kontrol langsung; posisi switch mengikuti kondisi relay asli (poll 2 detik).");
                // poll status board tiap 2 detik saat live
                if self.layout_live && self.layout_live_last.elapsed() >= Duration::from_secs(2) {
                    self.layout_live_last = std::time::Instant::now();
                    let ip = self.ip.trim().to_string();
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::LayoutPoll(fetch_status(&ip)));
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong("Tambah widget:");
                    for (kind, label, bind) in [
                        ("text", "Teks", ""),
                        ("value", "Nilai", "sensor.temp"),
                        ("clock", "Jam", "time.hhmm"),
                        ("gauge", "Gauge", "sensor.hum"),
                        ("button", "Tombol", ""),
                        ("switch", "Switch", ""),
                    ] {
                        if ui.button(format!("+ {label}")).clicked() {
                            let mut nw = lw(kind, label, bind, 20.0, 20.0, 140.0, 52.0);
                            if kind == "button" { nw.action = "backlight.toggle".into(); }
                            if kind == "switch" { nw.label = "Lampu".into(); nw.action = "gpio.toggle".into(); }
                            self.layout_screens[self.layout_screen].push(nw);
                            self.layout_sel = Some(self.layout_screens[self.layout_screen].len() - 1);
                        }
                    }
                    ui.separator();
                    ui.label("Tema:");
                    ui.selectable_value(&mut self.layout_theme, "dark".into(), "Dark");
                    ui.selectable_value(&mut self.layout_theme, "light".into(), "Light");
                    let theme_bg = if self.layout_theme == "dark" {
                        egui::Color32::from_rgb(15, 23, 42)
                    } else { egui::Color32::from_rgb(241, 245, 249) };
                    color_field(ui, "Latar layout:", &mut self.layout_bg, theme_bg);
                });
                ui.horizontal(|ui| {
                    ui.strong("Template:");
                    for (tname, sname, widgets) in layout_templates() {
                        if ui.button(tname).clicked() {
                            self.layout_screens = vec![widgets];
                            self.layout_screen_names = vec![sname.into()];
                            self.layout_screen = 0;
                            self.layout_sel = None;
                            self.layout_status = format!("template {tname} dimuat");
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.strong("Screen:");
                    for i in 0..self.layout_screens.len() {
                        let name = self.layout_screen_names[i].clone();
                        if ui.selectable_label(self.layout_screen == i, format!("{}: {name}", i + 1)).clicked() {
                            self.layout_screen = i;
                            self.layout_sel = None;
                        }
                    }
                    if ui.button("+ Screen").clicked() {
                        let n = self.layout_screens.len() + 1;
                        self.layout_screens.push(vec![lw("text", &format!("Screen {n}"), "", 10.0, 8.0, 300.0, 28.0)]);
                        self.layout_screen_names.push(format!("Screen {n}"));
                        self.layout_screen = self.layout_screens.len() - 1;
                        self.layout_sel = None;
                    }
                    if self.layout_screens.len() > 1 && ui.button("🗑 Screen ini").clicked() {
                        self.layout_screens.remove(self.layout_screen);
                        self.layout_screen_names.remove(self.layout_screen);
                        if self.layout_screen >= self.layout_screens.len() {
                            self.layout_screen = self.layout_screens.len() - 1;
                        }
                        self.layout_sel = None;
                    }
                    ui.label("Nama:");
                    let cur = self.layout_screen;
                    ui.add(egui::TextEdit::singleline(&mut self.layout_screen_names[cur]).desired_width(120.0));
                });
                ui.add_space(8.0);
                // kanvas 320x240 skala 1.7
                let scale = 1.7f32;
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(320.0 * scale, 240.0 * scale),
                    egui::Sense::click_and_drag(),
                );
                let painter = ui.painter_at(rect);
                let dark = self.layout_theme == "dark";
                let bg = hex_color(&self.layout_bg).unwrap_or(
                    if dark { egui::Color32::from_rgb(16, 23, 42) } else { egui::Color32::WHITE });
                let panel = if dark { egui::Color32::from_rgb(33, 41, 54) } else { egui::Color32::from_rgb(222, 235, 251) };
                let fg = if dark { egui::Color32::WHITE } else { egui::Color32::BLACK };
                painter.rect_filled(rect, 10.0, bg);
                painter.rect_stroke(rect, 10.0, egui::Stroke::new(3.0, egui::Color32::from_rgb(71, 85, 105)));
                // drag widget terpilih / klik untuk memilih
                if let Some(pos) = resp.interact_pointer_pos() {
                    let lx = (pos.x - rect.left()) / scale;
                    let ly = (pos.y - rect.top()) / scale;
                    if resp.clicked() {
                        self.layout_sel = self.layout_screens[self.layout_screen].iter().rposition(|w| {
                            lx >= w.x && lx <= w.x + w.w && ly >= w.y && ly <= w.y + w.h
                        });
                        // klik (tanpa drag) pada switch/tombol GPIO:
                        // live = gerakkan relay asli, mati = preview saja
                        if let Some(i) = self.layout_sel {
                            let (kind, action, pin, value, label) = {
                                let w = &self.layout_screens[self.layout_screen][i];
                                (w.kind.clone(), w.action.clone(), w.action_pin,
                                 w.action_value, w.label.clone())
                            };
                            let gpio_action = kind == "switch"
                                || (kind == "button"
                                    && (action == "gpio.toggle" || action == "gpio.set"));
                            if gpio_action && self.layout_live {
                                let query = if kind == "button" && action == "gpio.set" {
                                    format!("pin={pin}&value={value}")
                                } else {
                                    format!("pin={pin}&mode=toggle")
                                };
                                let ip = self.ip.trim().to_string();
                                let tx = self.tx.clone();
                                self.layout_live_msg =
                                    format!("mengirim {label} (GPIO{pin}) ke {ip} …");
                                std::thread::spawn(move || {
                                    let (state, msg) = match format!("{ip}:80")
                                        .parse::<std::net::SocketAddr>() {
                                        Ok(sa) => match TcpStream::connect_timeout(
                                            &sa, Duration::from_secs(3)) {
                                            Ok(mut st) => {
                                                let _ = st.set_read_timeout(
                                                    Some(Duration::from_secs(3)));
                                                let req = format!(
                                                    "GET /api/gpio?{query} HTTP/1.0\r\nHost: {ip}\r\nConnection: close\r\n\r\n");
                                                let _ = st.write_all(req.as_bytes());
                                                let mut body = String::new();
                                                let _ = st.read_to_string(&mut body);
                                                let resp = body.split("\r\n\r\n").nth(1)
                                                    .unwrap_or("").trim().to_string();
                                                // "OK TOGGLE 4 1" / "OK WRITE 4 1"
                                                let v = resp.split_whitespace().last()
                                                    .and_then(|x| x.parse::<i32>().ok());
                                                if resp.starts_with("OK") {
                                                    (v.map(|x| x != 0),
                                                     format!("{label} GPIO{pin}: {resp}"))
                                                } else {
                                                    (None, format!("{label} GPIO{pin}: {resp}"))
                                                }
                                            }
                                            Err(e) => (None,
                                                format!("tidak terhubung ke {ip}: {e}")),
                                        },
                                        Err(_) => (None, format!("IP tidak valid: {ip}")),
                                    };
                                    let _ = tx.send(Msg::LayoutLiveResult(pin, state, msg));
                                });
                            } else if kind == "switch" {
                                let w = &mut self.layout_screens[self.layout_screen][i];
                                w.switch_on = !w.switch_on;
                            }
                        }
                    }
                    if resp.dragged() {
                        if let Some(i) = self.layout_sel {
                            let d = resp.drag_delta() / scale;
                            let w = &mut self.layout_screens[self.layout_screen][i];
                            w.x = (w.x + d.x).clamp(0.0, 320.0 - w.w);
                            w.y = (w.y + d.y).clamp(0.0, 240.0 - w.h);
                        }
                    }
                }
                for (i, w) in self.layout_screens[self.layout_screen].iter().enumerate() {
                    let wr = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + w.x * scale, rect.top() + w.y * scale),
                        egui::vec2(w.w * scale, w.h * scale),
                    );
                    let w_panel = hex_color(&w.bg_color).unwrap_or(panel);
                    let w_fg = hex_color(&w.color).unwrap_or(fg);
                    let w_accent = hex_color(&w.accent)
                        .unwrap_or(egui::Color32::from_rgb(45, 125, 210));
                    painter.rect_filled(wr, 8.0, w_panel);
                    let stroke = if self.layout_sel == Some(i) {
                        egui::Stroke::new(2.5, egui::Color32::from_rgb(245, 158, 11))
                    } else {
                        egui::Stroke::new(1.0, egui::Color32::from_rgb(100, 116, 139))
                    };
                    painter.rect_stroke(wr, 8.0, stroke);
                    // label proporsional thd tinggi widget; text tanpa bind
                    // tidak didobel (label = isi), switch/button label sendiri
                    let is_text = w.bind.is_empty() && w.kind != "button"
                        && w.kind != "switch" && w.kind != "gauge";
                    let mut label_row = 0.0f32;
                    if !w.label.is_empty() && !is_text
                        && w.kind != "button" && w.kind != "switch" {
                        let inner_w = wr.width() - 12.0 * scale;
                        let lfs = fit_font_size((w.h * 0.22).clamp(7.0, 18.0) * scale,
                            6.0 * scale, inner_w, |fs| painter.layout_no_wrap(
                                w.label.clone(), egui::FontId::proportional(fs),
                                w_accent).size().x);
                        let lb_txt = ellipsize_fit(&w.label, inner_w, |t| painter
                            .layout_no_wrap(t.to_string(),
                                egui::FontId::proportional(lfs), w_accent).size().x);
                        label_row = lfs * 1.15 + 4.0;
                        painter.text(
                            egui::pos2(wr.left() + 6.0 * scale, wr.top() + label_row / 2.0 + 2.0),
                            egui::Align2::LEFT_CENTER,
                            lb_txt,
                            egui::FontId::proportional(lfs),
                            w_accent,
                        );
                    }
                    let val = {
                        let v = binding_sample(&w.bind, self.status.ok,
                            &self.status.status, &self.status.ip);
                        if v.is_empty() { w.label.clone() } else { v }
                    };
                    if w.kind == "gauge" {
                        let bar_h = (w.h * 0.18).clamp(6.0, 18.0) * scale;
                        let bar = egui::Rect::from_min_size(
                            egui::pos2(wr.left() + 10.0, wr.bottom() - bar_h - 8.0),
                            egui::vec2(wr.width() - 20.0, bar_h),
                        );
                        painter.rect_stroke(bar, 4.0, egui::Stroke::new(1.0, fg));
                        let fill = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * 0.65, bar.height()));
                        painter.rect_filled(fill, 4.0, w_accent);
                    }
                    if w.kind == "switch" {
                        // label atas proporsional, pill tengah, state bawah —
                        // semua diskalakan dari ukuran widget (sama dgn /display)
                        let inner_w = wr.width() - 12.0 * scale;
                        let lfs = fit_font_size(
                            if w.font_size > 0 { w.font_size as f32 * scale }
                            else { (w.h * 0.24).clamp(8.0, 20.0) * scale },
                            6.0 * scale, inner_w, |fs| painter.layout_no_wrap(
                                w.label.clone(), egui::FontId::proportional(fs),
                                w_fg).size().x);
                        let lb_txt = ellipsize_fit(&w.label, inner_w, |t| painter
                            .layout_no_wrap(t.to_string(),
                                egui::FontId::proportional(lfs), w_fg).size().x);
                        painter.text(
                            egui::pos2(wr.center().x, wr.top() + (w.h * 0.24).clamp(8.0, 20.0) * scale * 0.62),
                            egui::Align2::CENTER_CENTER, lb_txt,
                            egui::FontId::proportional(lfs), w_fg);
                        let pill_w = (w.w * 0.74).min(w.h * 1.35).max(24.0) * scale;
                        let pill_h = (w.h * 0.38).min(pill_w / scale * 0.55).max(13.0) * scale;
                        let pill = egui::Rect::from_center_size(
                            egui::pos2(wr.center().x, wr.center().y + 4.0 * scale),
                            egui::vec2(pill_w, pill_h));
                        painter.rect_filled(pill, pill_h / 2.0,
                            if w.switch_on { w_accent } else { egui::Color32::from_rgb(100, 116, 139) });
                        let knob_x = if w.switch_on { pill.right() - pill_h / 2.0 }
                                     else { pill.left() + pill_h / 2.0 };
                        painter.circle_filled(egui::pos2(knob_x, pill.center().y),
                            (pill_h / 2.0 - 3.0).max(4.0), egui::Color32::WHITE);
                        let st_txt = format!("GPIO{} {}",
                            w.action_pin, if w.switch_on { "ON" } else { "OFF" });
                        let sfs = fit_font_size((w.h * 0.18).clamp(7.0, 13.0) * scale,
                            6.0 * scale, inner_w, |fs| painter.layout_no_wrap(
                                st_txt.clone(), egui::FontId::proportional(fs),
                                w_fg).size().x);
                        let st_disp = ellipsize_fit(&st_txt, inner_w, |t| painter
                            .layout_no_wrap(t.to_string(),
                                egui::FontId::proportional(sfs), w_fg).size().x);
                        painter.text(
                            egui::pos2(wr.center().x, wr.bottom() - (w.h * 0.12).clamp(7.0, 13.0) * scale),
                            egui::Align2::CENTER_CENTER, st_disp,
                            egui::FontId::proportional(sfs), w_fg);
                    } else if w.kind == "button" {
                        let inner = wr.shrink(4.0);
                        painter.rect_filled(inner, 7.0, w_accent);
                        let inner_w = inner.width() - 12.0 * scale;
                        let fs = fit_font_size(
                            if w.font_size > 0 { w.font_size as f32 * scale }
                            else { (w.h * 0.34).clamp(11.0, 22.0) * scale },
                            6.0 * scale, inner_w, |f| painter.layout_no_wrap(
                                w.label.clone(), egui::FontId::proportional(f),
                                w_fg).size().x);
                        let lb_txt = ellipsize_fit(&w.label, inner_w, |t| painter
                            .layout_no_wrap(t.to_string(),
                                egui::FontId::proportional(fs), w_fg).size().x);
                        painter.text(inner.center(), egui::Align2::CENTER_CENTER,
                            lb_txt, egui::FontId::proportional(fs),
                            hex_color(&w.color).unwrap_or(egui::Color32::WHITE));
                    } else if w.kind != "text" || w.bind.is_empty() {
                        let big = w.kind == "clock" || w.bind == "spd.status";
                        let avail_h = (wr.height() - label_row - 10.0
                            - if w.kind == "gauge" { (w.h * 0.2).max(8.0) * scale + 6.0 } else { 0.0 })
                            .max(10.0);
                        let mut fs = if w.font_size > 0 {
                                (w.font_size as f32 * scale).min(avail_h) }
                            else if big { (avail_h * 0.92).min(46.0 * scale) }
                            else { (avail_h * 0.85).min(32.0 * scale) };
                        let inner_w = wr.width() - 12.0 * scale;
                        let fs = fit_font_size(fs, 6.0 * scale, inner_w,
                            |f| painter.layout_no_wrap(val.clone(),
                                egui::FontId::proportional(f), w_fg).size().x);
                        let val = ellipsize_fit(&val, inner_w, |t| painter
                            .layout_no_wrap(t.to_string(),
                                egui::FontId::proportional(fs), w_fg).size().x);
                        painter.text(
                            egui::pos2(wr.left() + 6.0 * scale, wr.top() + label_row
                                + (wr.height() - label_row) / 2.0),
                            egui::Align2::LEFT_CENTER,
                            val,
                            egui::FontId::proportional(fs),
                            if w.bind == "spd.status" && w.color.is_empty() {
                                status_color(&self.status.status)
                            } else { w_fg },
                        );
                    }
                }
                ui.add_space(8.0);
                // properti widget terpilih
                if let Some(i) = self.layout_sel {
                    if i < self.layout_screens[self.layout_screen].len() {
                        ui.strong(format!("Widget terpilih: {} ({})", self.layout_screens[self.layout_screen][i].label, self.layout_screens[self.layout_screen][i].kind));
                        ui.horizontal(|ui| {
                            ui.label("Label:");
                            ui.add(egui::TextEdit::singleline(&mut self.layout_screens[self.layout_screen][i].label).desired_width(160.0));
                            ui.label("Binding data:");
                            egui::ComboBox::from_id_salt("bind")
                                .selected_text(binding_label(&self.layout_screens[self.layout_screen][i].bind))
                                .width(260.0)
                                .show_ui(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                                        ui.selectable_value(&mut self.layout_screens[self.layout_screen][i].bind,
                                            String::new(), "(teks tetap — pakai label)");
                                        for (group, items) in BINDINGS {
                                            ui.separator();
                                            ui.strong(*group);
                                            for (b, label) in *items {
                                                ui.selectable_value(
                                                    &mut self.layout_screens[self.layout_screen][i].bind,
                                                    b.to_string(), format!("{label}  ({b})"));
                                            }
                                        }
                                    });
                                });
                            // bind bebas: ketik manual, mis. gpio.7 untuk pin lain
                            ui.add(egui::TextEdit::singleline(
                                &mut self.layout_screens[self.layout_screen][i].bind)
                                .desired_width(130.0)
                                .hint_text("atau ketik: gpio.7"));
                            if ui.button("🗑 Hapus widget").clicked() {
                                self.layout_screens[self.layout_screen].remove(i);
                                self.layout_sel = None;
                            }
                        });
                        if self.layout_sel.is_some() {
                            let w = &mut self.layout_screens[self.layout_screen][i];
                            ui.horizontal(|ui| {
                                ui.label("X"); ui.add(egui::Slider::new(&mut w.x, 0.0..=300.0));
                                ui.label("Y"); ui.add(egui::Slider::new(&mut w.y, 0.0..=220.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Lebar"); ui.add(egui::Slider::new(&mut w.w, 40.0..=320.0));
                                ui.label("Tinggi"); ui.add(egui::Slider::new(&mut w.h, 24.0..=240.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Ukuran teks:");
                                let mut auto = w.font_size == 0;
                                if ui.checkbox(&mut auto, "auto proporsional").changed() {
                                    w.font_size = if auto { 0 } else { 24 };
                                }
                                if w.font_size > 0 {
                                    ui.add(egui::Slider::new(&mut w.font_size, 8..=72).suffix(" px"));
                                }
                            });
                            ui.horizontal(|ui| {
                                color_field(ui, "Warna teks:", &mut w.color, fg);
                                color_field(ui, "Latar:", &mut w.bg_color, panel);
                                color_field(ui, "Aksen:", &mut w.accent,
                                    egui::Color32::from_rgb(45, 125, 210));
                            });
                            if w.kind == "switch" {
                                ui.horizontal(|ui| {
                                    ui.label("Switch GPIO (saklar/relay):");
                                    pin_dropdown(ui, "switch-pin", &mut w.action_pin);
                                    ui.checkbox(&mut w.switch_on, "preview ON");
                                });
                                ui.weak("Pilih pin dari dropdown (hanya GPIO aman: tanpa LCD/touch, USB, UART, flash/PSRAM, input SPD). Tap switch di LCD/TV — atau klik di kanvas saat Kontrol langsung aktif — men-toggle GPIO ini.");
                            }
                            if w.kind == "gauge" {
                                ui.horizontal(|ui| {
                                    ui.label("Gauge min:");
                                    ui.add(egui::DragValue::new(&mut w.min).speed(1.0));
                                    ui.label("max:");
                                    ui.add(egui::DragValue::new(&mut w.max).speed(1.0));
                                });
                            }
                            if w.kind == "button" {
                                ui.horizontal(|ui| {
                                    ui.label("Aksi tap:");
                                    egui::ComboBox::from_id_salt("action")
                                        .selected_text(if w.action.is_empty() { "(tidak ada)".to_string() } else { w.action.clone() })
                                        .show_ui(ui, |ui| {
                                            for a in ["", "backlight.toggle", "screen.next", "screen.prev", "screen.goto", "gpio.toggle", "gpio.set", "mqtt.publish"] {
                                                ui.selectable_value(&mut w.action, a.into(), if a.is_empty() { "(tidak ada)" } else { a });
                                            }
                                        });
                                    match w.action.as_str() {
                                        "screen.goto" => {
                                            ui.label("ke screen id:");
                                            ui.add(egui::TextEdit::singleline(&mut w.action_target).desired_width(110.0));
                                        }
                                        "gpio.toggle" => {
                                            ui.label("GPIO:");
                                            pin_dropdown(ui, "button-pin", &mut w.action_pin);
                                        }
                                        "gpio.set" => {
                                            ui.label("GPIO:");
                                            pin_dropdown(ui, "button-pin-set", &mut w.action_pin);
                                            ui.label("nilai:");
                                            ui.selectable_value(&mut w.action_value, 1, "1");
                                            ui.selectable_value(&mut w.action_value, 0, "0");
                                        }
                                        "mqtt.publish" => {
                                            ui.label("topic:");
                                            ui.add(egui::TextEdit::singleline(&mut w.action_target).desired_width(160.0));
                                        }
                                        _ => {}
                                    }
                                });
                                ui.weak("GPIO LCD/touch (10,11,12,13,14,15,21,48) dan input 17/18 ditolak firmware.");
                            }
                        }
                    }
                } else {
                    ui.weak("Klik widget di kanvas untuk memilih, lalu drag untuk menggeser.");
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label("IP board:");
                    self.ip_field(ui, 140.0);
                    if ui.add(egui::Button::new("📤 Kirim layout ke board").min_size(egui::vec2(200.0, 34.0))).clicked() {
                        let fixed = clamp_layout(&mut self.layout_screens);
                        let json = build_layout_json(&self.layout_theme, &self.layout_bg, &self.layout_screen_names, &self.layout_screens);
                        if fixed > 0 {
                            self.layout_status = format!("{fixed} widget dijepit ke batas 320x240 sebelum kirim");
                        }
                        let ip = self.ip.clone();
                        let tx = self.tx.clone();
                        self.layout_status = format!("mengirim layout {} byte ke {ip} …", json.len());
                        std::thread::spawn(move || {
                            let msg = match format!("{ip}:80").parse::<std::net::SocketAddr>() {
                                Ok(sa) => match TcpStream::connect_timeout(&sa, Duration::from_secs(3)) {
                                    Ok(mut st) => {
                                        let _ = st.set_read_timeout(Some(Duration::from_secs(3)));
                                        let req = format!(
                                            "POST /layout HTTP/1.0\r\nHost: {ip}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                            json.len(), json
                                        );
                                        let _ = st.write_all(req.as_bytes());
                                        let mut body = String::new();
                                        let _ = st.read_to_string(&mut body);
                                        format!("layout terkirim: {}", body.split("\r\n\r\n").nth(1).unwrap_or("").trim())
                                    }
                                    Err(e) => format!("gagal konek {ip}: {e} (board harus firmware LCD + WiFi sama)"),
                                },
                                Err(_) => format!("IP tidak valid: {ip}"),
                            };
                            let _ = tx.send(Msg::ProvDone(msg));
                        });
                    }
                    if ui.add_enabled(!self.layout_importing, egui::Button::new("📥 Ambil layout dari board").min_size(egui::vec2(200.0, 34.0))).clicked() {
                        let ip = self.ip.trim().to_string();
                        let tx = self.tx.clone();
                        self.layout_importing = true;
                        self.layout_status = format!("mengambil layout dari {ip} …");
                        std::thread::spawn(move || {
                            let _ = tx.send(Msg::LayoutImported(fetch_layout(&ip)));
                        });
                    }
                    if self.layout_backup.is_some() && ui.button("↩ Kembalikan layout sebelum impor").clicked() {
                        if let Some((screens, names, theme, bg)) = self.layout_backup.take() {
                            self.layout_screens = screens;
                            self.layout_screen_names = names;
                            self.layout_theme = theme;
                            self.layout_bg = bg;
                            self.layout_screen = 0;
                            self.layout_sel = None;
                            self.layout_status = "layout sebelum impor dikembalikan".into();
                        }
                    }
                    if ui.button("💾 Simpan layout.json").clicked() {
                        let fixed = clamp_layout(&mut self.layout_screens);
                        let json = build_layout_json(&self.layout_theme, &self.layout_bg, &self.layout_screen_names, &self.layout_screens);
                        if fixed > 0 {
                            self.layout_status = format!("{fixed} widget dijepit ke batas 320x240 sebelum simpan");
                        }
                        let path = format!("{}/layout.json", self.project_dir);
                        match std::fs::write(&path, json) {
                            Ok(_) => self.layout_status = format!("tersimpan di {path}"),
                            Err(e) => self.layout_status = format!("gagal simpan: {e}"),
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("🌦 Kota cuaca:");
                    ui.add(egui::TextEdit::singleline(&mut self.wx_city).desired_width(110.0));
                    ui.label("Lat:");
                    ui.add(egui::TextEdit::singleline(&mut self.wx_lat).desired_width(80.0));
                    ui.label("Lon:");
                    ui.add(egui::TextEdit::singleline(&mut self.wx_lon).desired_width(90.0));
                    if ui.button("Simpan lokasi ke board").clicked() {
                        let ip = self.ip.trim().to_string();
                        let body = format!("lat={}&lon={}&city={}",
                            urlencode(self.wx_lat.trim()), urlencode(self.wx_lon.trim()),
                            urlencode(self.wx_city.trim()));
                        let city = self.wx_city.clone();
                        let tx = self.tx.clone();
                        self.layout_status = format!("menyimpan lokasi cuaca {city} ke {ip} …");
                        std::thread::spawn(move || {
                            let msg = match format!("{ip}:80").parse::<std::net::SocketAddr>() {
                                Ok(sa) => match TcpStream::connect_timeout(&sa, Duration::from_secs(3)) {
                                    Ok(mut st) => {
                                        let _ = st.set_read_timeout(Some(Duration::from_secs(3)));
                                        let req = format!(
                                            "POST /api/weather/config HTTP/1.0\r\nHost: {ip}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                            body.len(), body);
                                        let _ = st.write_all(req.as_bytes());
                                        let mut resp = String::new();
                                        let _ = st.read_to_string(&mut resp);
                                        if resp.contains("200") {
                                            format!("lokasi cuaca tersimpan: {city} (board fetch ulang cuaca/udara)")
                                        } else {
                                            format!("gagal simpan lokasi: {}", resp.lines().next().unwrap_or(""))
                                        }
                                    }
                                    Err(e) => format!("gagal konek {ip}: {e}"),
                                },
                                Err(_) => format!("IP tidak valid: {ip}"),
                            };
                            let _ = tx.send(Msg::ProvDone(msg));
                        });
                    }
                    ui.weak("binding weather.*/air.* ikut lokasi ini; crypto.btc/eth dari Binance");
                });
                if !self.layout_status.is_empty() {
                    ui.monospace(&self.layout_status);
                }
                if !self.prov_status.is_empty() {
                    ui.monospace(&self.prov_status);
                }
                ui.weak("Kirim layout butuh board firmware varian LCD (ILI9341/ST7789) dan terhubung WiFi yang sama. Tanpa LCD fisik, kanvas ini jadi preview-nya.");
                });
            }
            Tab::Desain => {
              egui::ScrollArea::vertical()
                .id_salt("desain-page")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                let board = &BOARDS[self.board_idx];
                ui.horizontal(|ui| {
                    ui.label("Board ESP32:");
                    egui::ComboBox::from_id_salt("board")
                        .width(300.0)
                        .selected_text(board.name)
                        .show_ui(ui, |ui| {
                            for (i, b) in BOARDS.iter().enumerate() {
                                ui.selectable_value(&mut self.board_idx, i, b.name);
                            }
                        });
                    ui.label(format!(
                        "flash {}MB · PSRAM {}MB · {}",
                        board.flash_mb, board.psram_mb, board.wifi
                    ));
                });
                ui.weak(board.note);
                ui.weak(format!("Pin cadangan: {}", board.reserved));
                ui.weak(format!("Urutan pin kiri (atas→bawah): {}", board.pins_left.join(" · ")));
                ui.weak(format!("Urutan pin kanan (atas→bawah): {}", board.pins_right.join(" · ")));
                ui.weak("Selalu cocokkan dengan tulisan (silkscreen) di board fisik sebelum colok.");
                ui.separator();

                ui.columns(2, |cols| {
                    // kiri: katalog komponen
                    cols[0].heading("Tambah komponen");
                    egui::ScrollArea::vertical()
                        .id_salt("catalog")
                        .max_height(300.0)
                        .show(&mut cols[0], |ui| {
                            let mut last_cat = "";
                            for (i, c) in COMPONENTS.iter().enumerate() {
                                if c.category != last_cat {
                                    last_cat = c.category;
                                    ui.add_space(6.0);
                                    ui.strong(last_cat);
                                }
                                if ui.button(format!("+ {}", c.name)).clicked() {
                                    self.chosen.push(i);
                                }
                            }
                        });
                    // kanan: terpilih + power + opsi
                    cols[1].heading("Desain terpilih");
                    let mut remove: Option<usize> = None;
                    for (pos, &ci) in self.chosen.iter().enumerate() {
                        cols[1].horizontal(|ui| {
                            ui.label(COMPONENTS[ci].name);
                            if ui.small_button("✕").clicked() {
                                remove = Some(pos);
                            }
                        });
                    }
                    if let Some(pos) = remove {
                        self.chosen.remove(pos);
                    }
                    cols[1].add_space(6.0);
                    cols[1].horizontal(|ui| {
                        ui.label("Modul power:");
                        egui::ComboBox::from_id_salt("power")
                            .width(260.0)
                            .selected_text(POWER[self.power_idx].name)
                            .show_ui(ui, |ui| {
                                for (i, pw) in POWER.iter().enumerate() {
                                    ui.selectable_value(&mut self.power_idx, i, pw.name);
                                }
                            });
                    });
                    cols[1].checkbox(&mut self.want_web, "Webserver dashboard + config");
                    cols[1].checkbox(&mut self.want_ota, "Update OTA lewat web");
                    cols[1].checkbox(&mut self.want_lcd_layout, "Layout PanelForge di LCD");
                });
                ui.separator();

                // hasil auto-assign + wiring + diagram
                let chosen_comps: Vec<Component> =
                    self.chosen.iter().map(|&i| COMPONENTS[i].clone()).collect();
                let design = designer::assign(board, &chosen_comps);
                let power = &POWER[self.power_idx];
                let advice = designer::webserver_advice(
                    board,
                    self.want_web,
                    self.want_ota,
                    self.want_lcd_layout,
                );
                ui.horizontal(|ui| {
                    ui.strong(format!(
                        "Estimasi arus total ~{}mA · power {} maks ~{}mA",
                        design.total_ma, power.name, power.max_ma
                    ));
                    if design.total_ma > power.max_ma {
                        ui.colored_label(
                            egui::Color32::from_rgb(248, 113, 113),
                            "⚠️ power kurang, naikkan modul / pisah rel",
                        );
                    }
                });
                for w in &design.warnings {
                    ui.colored_label(egui::Color32::from_rgb(251, 191, 36), format!("⚠️ {w}"));
                }
                for a in &advice {
                    ui.weak(a);
                }

                // Diagram wiring realistis: foto perangkat kiri/kanan, board di
                // tengah, garis berwarna per pin menuju titik pin di board.
                {
                    let rows = ((design.assigned.len() + 1) / 2).max(1);
                    let h = (rows as f32 * 168.0 + 20.0).clamp(220.0, 900.0);
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), h),
                        egui::Sense::hover(),
                    );
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 10.0, egui::Color32::from_rgb(248, 250, 252));

                    // board di tengah (foto realistis)
                    let board_w = 150.0;
                    let board_h = (h - 40.0).clamp(200.0, 460.0);
                    let board_rect = egui::Rect::from_center_size(
                        rect.center(),
                        egui::vec2(board_w, board_h),
                    );
                    if let Some(tex) = self.texture(ctx, "board-esp32s3") {
                        painter.image(
                            tex.id(),
                            board_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    painter.rect_stroke(board_rect, 6.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(30, 58, 95)));
                    painter.text(
                        egui::pos2(board_rect.center().x, board_rect.bottom() + 12.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{} · {}MB/{}MB", board.name, board.flash_mb, board.psram_mb),
                        egui::FontId::proportional(12.0),
                        egui::Color32::from_rgb(15, 23, 42),
                    );

                    let palette = [
                        egui::Color32::from_rgb(220, 38, 38),
                        egui::Color32::from_rgb(37, 99, 235),
                        egui::Color32::from_rgb(22, 163, 74),
                        egui::Color32::from_rgb(217, 119, 6),
                        egui::Color32::from_rgb(147, 51, 234),
                        egui::Color32::from_rgb(8, 145, 178),
                        egui::Color32::from_rgb(219, 39, 119),
                        egui::Color32::from_rgb(65, 65, 65),
                    ];
                    let mut color_i = 0usize;
                    // label urutan pin fisik di kedua tepi board
                    let pin_y = |idx: usize, total: usize| -> f32 {
                        board_rect.top() + 14.0
                            + (board_rect.height() - 28.0) * (idx as f32)
                                / ((total.max(2) - 1) as f32)
                    };
                    for (i, label) in board.pins_left.iter().enumerate() {
                        painter.text(
                            egui::pos2(board_rect.left() + 3.0, pin_y(i, board.pins_left.len())),
                            egui::Align2::LEFT_CENTER,
                            *label,
                            egui::FontId::proportional(9.0),
                            egui::Color32::from_rgb(15, 23, 42),
                        );
                    }
                    for (i, label) in board.pins_right.iter().enumerate() {
                        painter.text(
                            egui::pos2(board_rect.right() - 3.0, pin_y(i, board.pins_right.len())),
                            egui::Align2::RIGHT_CENTER,
                            *label,
                            egui::FontId::proportional(9.0),
                            egui::Color32::from_rgb(15, 23, 42),
                        );
                    }
                    // posisi pin board sesuai urutan fisik; fallback berurutan
                    let mut used_left: Vec<usize> = Vec::new();
                    let mut used_right: Vec<usize> = Vec::new();
                    let mut fallback_y = board_rect.top() + 24.0;
                    // Y label ujung-board yang sudah dipakai per sisi, untuk
                    // stagger supaya label pin berdekatan tidak tumpang tindih.
                    let mut label_ys_left: Vec<f32> = Vec::new();
                    let mut label_ys_right: Vec<f32> = Vec::new();

                    for (i, a) in design.assigned.iter().enumerate() {
                        let left = i % 2 == 0;
                        let row = i / 2;
                        let cy = rect.top() + 92.0 + row as f32 * 168.0;
                        let img_w = 150.0;
                        let img_h = 118.0;
                        let cx = if left {
                            rect.left() + img_w / 2.0 + 16.0
                        } else {
                            rect.right() - img_w / 2.0 - 16.0
                        };
                        let crect = egui::Rect::from_center_size(
                            egui::pos2(cx, cy),
                            egui::vec2(img_w, img_h),
                        );
                        let asset = asset_for(a.comp.id);
                        if let Some(tex) = self.texture(ctx, asset) {
                            painter.image(
                                tex.id(),
                                crect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        } else {
                            painter.rect_filled(crect, 8.0, egui::Color32::from_rgb(51, 65, 85));
                        }
                        painter.rect_stroke(crect, 6.0, egui::Stroke::new(1.5, egui::Color32::from_rgb(100, 116, 139)));
                        painter.text(
                            egui::pos2(cx, crect.bottom() + 11.0),
                            egui::Align2::CENTER_CENTER,
                            if a.instance > 1 {
                                format!("{} #{}", a.comp.name, a.instance)
                            } else {
                                a.comp.name.to_string()
                            },
                            egui::FontId::proportional(11.5),
                            egui::Color32::from_rgb(15, 23, 42),
                        );
                        painter.text(
                            egui::pos2(cx, crect.bottom() + 24.0),
                            egui::Align2::CENTER_CENTER,
                            format!("Pin: {}", a.comp.pin_order),
                            egui::FontId::proportional(9.5),
                            egui::Color32::from_rgb(71, 85, 105),
                        );

                        // garis per pin: komponen -> pin board, plus VCC/GND
                        let mut wires: Vec<(String, String)> = a.pins.clone();
                        wires.push(("VCC".into(), a.comp.vcc.to_string()));
                        wires.push(("GND".into(), "GND".into()));
                        let n = wires.len() as f32;
                        for (wi, (pin, gpio)) in wires.iter().enumerate() {
                            let color = if pin == "VCC" {
                                egui::Color32::from_rgb(220, 38, 38)
                            } else if pin == "GND" {
                                egui::Color32::from_rgb(30, 30, 30)
                            } else {
                                let c = palette[color_i % palette.len()];
                                color_i += 1;
                                c
                            };
                            let from_y = crect.top() + (wi as f32 + 0.5) * (img_h / n);
                            let from = if left {
                                egui::pos2(crect.right(), from_y)
                            } else {
                                egui::pos2(crect.left(), from_y)
                            };
                            // cari posisi pin fisik di board: label assignment
                            // "GPIO11 (MOSI)" -> pin fisik "11"; "3V3"/"GND" apa adanya.
                            // (Bug lama: want="11 (MOSI)" tidak pernah cocok,
                            //  kabel SPI jatuh ke posisi fallback berurutan.)
                            let want_owned: String = match gpio.strip_prefix("GPIO") {
                                Some(rest) => rest
                                    .chars()
                                    .take_while(|c| c.is_ascii_digit())
                                    .collect(),
                                None => gpio.clone(),
                            };
                            let want = want_owned.as_str();
                            let find_pin = |pins: &[&str], used: &[usize]| -> Option<usize> {
                                pins.iter()
                                    .enumerate()
                                    .find(|(i, l)| **l == want && !used.contains(i))
                                    .map(|(i, _)| i)
                                    .or_else(|| {
                                        pins.iter().position(|l| *l == want)
                                    })
                            };
                            let (to, label_pos, align) = {
                                let primary = if left {
                                    find_pin(board.pins_left, &used_left)
                                        .map(|i| (true, i))
                                } else {
                                    find_pin(board.pins_right, &used_right)
                                        .map(|i| (false, i))
                                };
                                let found = primary.or_else(|| {
                                    if left {
                                        find_pin(board.pins_right, &used_right)
                                            .map(|i| (false, i))
                                    } else {
                                        find_pin(board.pins_left, &used_left)
                                            .map(|i| (true, i))
                                    }
                                });
                                match found {
                                    Some((is_left, idx)) => {
                                        if is_left {
                                            used_left.push(idx);
                                        } else {
                                            used_right.push(idx);
                                        }
                                        let total = if is_left {
                                            board.pins_left.len()
                                        } else {
                                            board.pins_right.len()
                                        };
                                        let y = pin_y(idx, total);
                                        if is_left {
                                            (
                                                egui::pos2(board_rect.left(), y),
                                                egui::pos2(board_rect.left() - 4.0, y),
                                                egui::Align2::RIGHT_CENTER,
                                            )
                                        } else {
                                            (
                                                egui::pos2(board_rect.right(), y),
                                                egui::pos2(board_rect.right() + 4.0, y),
                                                egui::Align2::LEFT_CENTER,
                                            )
                                        }
                                    }
                                    None => {
                                        let y = fallback_y;
                                        fallback_y += 17.0;
                                        if fallback_y > board_rect.bottom() - 12.0 {
                                            fallback_y = board_rect.top() + 24.0;
                                        }
                                        if left {
                                            (
                                                egui::pos2(board_rect.left(), y),
                                                egui::pos2(board_rect.left() - 4.0, y),
                                                egui::Align2::RIGHT_CENTER,
                                            )
                                        } else {
                                            (
                                                egui::pos2(board_rect.right(), y),
                                                egui::pos2(board_rect.right() + 4.0, y),
                                                egui::Align2::LEFT_CENTER,
                                            )
                                        }
                                    }
                                }
                            };
                            // kabel melengkung (polyline bezier sederhana)
                            let mid_x = (from.x + to.x) / 2.0;
                            let mut pts = Vec::new();
                            for t in 0..=20 {
                                let t = t as f32 / 20.0;
                                let p0 = from;
                                let p1 = egui::pos2(mid_x, from.y);
                                let p2 = egui::pos2(mid_x, to.y);
                                let p3 = to;
                                let mt = 1.0 - t;
                                pts.push(egui::pos2(
                                    mt * mt * mt * p0.x
                                        + 3.0 * mt * mt * t * p1.x
                                        + 3.0 * mt * t * t * p2.x
                                        + t * t * t * p3.x,
                                    mt * mt * mt * p0.y
                                        + 3.0 * mt * mt * t * p1.y
                                        + 3.0 * mt * t * t * p2.y
                                        + t * t * t * p3.y,
                                ));
                            }
                            painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, color)));
                            painter.circle_filled(from, 3.5, color);
                            painter.circle_filled(to, 4.0, color);
                            painter.circle_stroke(to, 4.0, egui::Stroke::new(1.0, egui::Color32::WHITE));
                            // label pin: latar putih + di atas garis, tidak tertutup
                            let font = egui::FontId::proportional(11.0);
                            let draw_label = |painter: &egui::Painter,
                                              pos: egui::Pos2,
                                              align: egui::Align2,
                                              text: &str,
                                              color: egui::Color32| {
                                let galley = painter.layout_no_wrap(
                                    text.to_string(),
                                    font.clone(),
                                    color,
                                );
                                let size = galley.size();
                                let min = match align {
                                    egui::Align2::LEFT_CENTER => {
                                        egui::pos2(pos.x, pos.y - size.y / 2.0)
                                    }
                                    egui::Align2::RIGHT_CENTER => {
                                        egui::pos2(pos.x - size.x, pos.y - size.y / 2.0)
                                    }
                                    _ => egui::pos2(pos.x - size.x / 2.0, pos.y - size.y / 2.0),
                                };
                                let bg = egui::Rect::from_min_size(min, size)
                                    .expand2(egui::vec2(3.0, 1.5));
                                painter.rect_filled(
                                    bg,
                                    3.0,
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 235),
                                );
                                painter.galley(min, galley, color);
                            };
                            draw_label(
                                &painter,
                                egui::pos2(
                                    if left {
                                        from.x + 6.0 + (wi % 2) as f32 * 26.0
                                    } else {
                                        from.x - 6.0 - (wi % 2) as f32 * 26.0
                                    },
                                    from.y - 8.0,
                                ),
                                if left { egui::Align2::LEFT_CENTER } else { egui::Align2::RIGHT_CENTER },
                                pin,
                                color,
                            );
                            // Stagger label ujung board: geser ke bawah sampai
                            // berjarak >=14px dari label lain di sisi yang sama
                            // (pin LCD 10-15 berurutan rapat di tepi board).
                            let label_side_left = align == egui::Align2::RIGHT_CENTER;
                            let taken = if label_side_left {
                                &mut label_ys_left
                            } else {
                                &mut label_ys_right
                            };
                            let mut ly = label_pos.y - 9.0;
                            for _ in 0..40 {
                                if taken.iter().all(|&y| (y - ly).abs() >= 14.0) {
                                    break;
                                }
                                ly += 14.0;
                                if ly > board_rect.bottom() - 6.0 {
                                    ly = board_rect.top() + 10.0;
                                }
                            }
                            taken.push(ly);
                            draw_label(
                                &painter,
                                egui::pos2(label_pos.x, ly),
                                align,
                                gpio,
                                color,
                            );
                        }
                    }
                }

                egui::ScrollArea::vertical()
                    .id_salt("wiring")
                    .max_height(400.0)
                    .show(ui, |ui| {
                        for a in &design.assigned {
                            ui.strong(a.comp.name);
                            ui.weak(format!("Urutan pin modul: {}", a.comp.pin_order));
                            for (pin, gpio) in &a.pins {
                                ui.monospace(format!("  {pin}  ->  {gpio}   (power {})", a.comp.vcc));
                            }
                            ui.weak(a.comp.note);
                        }
                    });

                ui.horizontal(|ui| {
                    if ui.button("💾 Ekspor wiring.md + sketch .ino + design.json").clicked() {
                        let dir = format!("{}/design", self.project_dir);
                        let _ = std::fs::create_dir_all(&dir);
                        let md = designer::wiring_markdown(board, &design, power, &advice);
                        let ino = designer::sketch(board, &design, self.want_web, &self.ssid);
                        let json = format!(
                            "{{\"board\":\"{}\",\"power\":\"{}\",\"components\":[{}],\"webserver\":{},\"ota\":{},\"lcd_layout\":{}}}",
                            board.id,
                            power.id,
                            chosen_comps.iter().map(|c| format!("\"{}\"", c.id)).collect::<Vec<_>>().join(","),
                            self.want_web, self.want_ota, self.want_lcd_layout
                        );
                        let r1 = std::fs::write(format!("{dir}/wiring.md"), md);
                        let r2 = std::fs::write(format!("{dir}/designer.ino"), ino);
                        let r3 = std::fs::write(format!("{dir}/design.json"), json);
                        self.export_status = if r1.is_ok() && r2.is_ok() && r3.is_ok() {
                            format!("tersimpan di {dir}/ (wiring.md, designer.ino, design.json)")
                        } else {
                            "gagal menulis file ekspor".into()
                        };
                    }
                    ui.weak(&self.export_status);
                });
                });
            }
            Tab::Provisioning => {
                ui.heading("Provisioning WiFi via USB");
                ui.label("Urutan: colok ESP32 ke USB → Deteksi → Scan WiFi → pilih SSID + isi password → Kirim. Tersimpan di NVS board, langsung konek tanpa AP.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Port USB:");
                    egui::ComboBox::from_id_salt("provport")
                        .selected_text(if self.port.is_empty() { "(tidak ada)" } else { &self.port })
                        .show_ui(ui, |ui| {
                            for p in self.ports.clone() {
                                ui.selectable_value(&mut self.port, p.clone(), p);
                            }
                        });
                    if ui.button("Refresh").clicked() {
                        self.refresh_ports();
                    }
                    if ui.button("1) Deteksi board (PING)").clicked() {
                        self.serial_cmd("PING".into(), 3);
                    }
                    if ui.button("2) Scan WiFi dari ESP32").clicked() {
                        self.serial_cmd("SCAN".into(), 8);
                    }
                });
                ui.add_space(8.0);
                if !self.ap_list.is_empty() {
                    ui.label("Jaringan ketemu (klik untuk pilih):");
                    egui::ScrollArea::vertical()
                        .id_salt("aplist")
                        .max_height(160.0)
                        .show(ui, |ui| {
                            for (ssid, rssi) in self.ap_list.clone() {
                                if ui
                                    .selectable_label(self.ssid == ssid, format!("{ssid}   ({rssi} dBm)"))
                                    .clicked()
                                {
                                    self.ssid = ssid;
                                }
                            }
                        });
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    ui.label("SSID:");
                    ui.add(egui::TextEdit::singleline(&mut self.ssid).desired_width(240.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Password:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.wifi_pass)
                            .password(true)
                            .desired_width(240.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.ssid.is_empty(), egui::Button::new("3) Kirim SSID+password via USB"))
                        .clicked()
                    {
                        let cmd = format!("WIFI\t{}\t{}", self.ssid, self.wifi_pass);
                        self.serial_cmd(cmd, 20);
                    }
                    if ui.button("Cek status").clicked() {
                        self.serial_cmd("STATUS".into(), 3);
                    }
                });
                if !self.prov_status.is_empty() {
                    ui.add_space(8.0);
                    ui.monospace(&self.prov_status);
                }
                ui.add_space(8.0);
                ui.weak("Catatan: serial monitor di tab Flash harus berhenti dulu (port dipakai satu program). Firmware harus yang sudah ada protokol provisioning (firmware SPD / sketch hasil Designer).");
            }
            Tab::Flash => {
                download_mode_note(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Port:");
                    egui::ComboBox::from_id_salt("port")
                        .selected_text(if self.port.is_empty() { "(tidak ada)" } else { &self.port })
                        .show_ui(ui, |ui| {
                            for p in self.ports.clone() {
                                ui.selectable_value(&mut self.port, p.clone(), p);
                            }
                        });
                    if ui.button("Refresh").clicked() {
                        self.refresh_ports();
                        self.push_log(format!("port terdeteksi: {:?}", self.ports));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Folder proyek:");
                    ui.add(egui::TextEdit::singleline(&mut self.project_dir).desired_width(320.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Firmware:");
                    egui::ComboBox::from_id_salt("env")
                        .selected_text(match self.env.as_str() {
                            "esp32-s3-n8r2-lcd-ili9341" => "LCD ILI9341 + PanelForge",
                            "esp32-s3-n8r2-lcd-st7789" => "LCD ST7789 + PanelForge",
                            _ => "Tanpa LCD",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.env, "esp32-s3-n8r2".into(), "Tanpa LCD");
                            ui.selectable_value(&mut self.env, "esp32-s3-n8r2-lcd-ili9341".into(), "LCD ILI9341 + PanelForge");
                            ui.selectable_value(&mut self.env, "esp32-s3-n8r2-lcd-st7789".into(), "LCD ST7789 + PanelForge");
                        });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.flashing, egui::Button::new("Build saja"))
                        .clicked()
                    {
                        self.run_pio(false);
                    }
                    if ui
                        .add_enabled(!self.flashing, egui::Button::new("⚡ Flash ke ESP32"))
                        .clicked()
                    {
                        self.run_pio(true);
                    }
                    let sl = if self.serial_on.load(Ordering::Relaxed) {
                        "Stop serial"
                    } else {
                        "Serial monitor"
                    };
                    if ui.button(sl).clicked() {
                        self.toggle_serial();
                    }
                    if self.flashing {
                        ui.spinner();
                        ui.label("lagi jalan…");
                    }
                });
                ui.label("Kalau flash gagal masuk download mode: tahan BOOT, tekan-lepas RST/EN, lepas BOOT, flash lagi.");
                ui.separator();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for l in &self.log {
                            ui.monospace(l);
                        }
                    });
            }
            Tab::Wiring => {
                ui.heading("Wiring modul PC817 2 channel");
                ui.add_space(6.0);
                ui.monospace(
                    "Sisi ESP32 (output modul):\n\
                     \x20 VCC  -> 3V3\n\
                     \x20 GND  -> GND\n\
                     \x20 OUT1 -> GPIO18  (kontak NO)\n\
                     \x20 OUT2 -> GPIO17  (kontak NC; GPIO19/20 = USB S3)\n\n\
                     Sisi lapangan (input modul) — cabut 2 jumper kuning dulu:\n\
                     \x20 +5V supply terpisah -> COM SPD\n\
                     \x20 NO SPD -> IN1\n\
                     \x20 NC SPD -> IN2\n\
                     \x20 G1 + G2 -> minus supply 5V (GND_iso)\n\n\
                     GND_iso JANGAN digabung ke GND ESP32.\n\
                     Jangan masukkan 230V ke ESP32/modul — yang dimonitor\n\
                     cuma kontak kering COM/NO/NC.\n\n\
                     LCD SPI 320x240 (opsional, env LCD):
\
                     \x20 MOSI 11, SCLK 12, MISO 13, CS 10, DC 14, RST 21, BL 48
\
                     \x20 Touch CST816 I2C: SDA 8, SCL 9
\
                     \x20 Layout PanelForge: POST /layout ke IP ESP32

\
                     Arti status:\n\
                     \x20 SEHAT        NO terbuka,  NC tertutup\n\
                     \x20 RUSAK        NO tertutup, NC terbuka (cartridge merah)\n\
                     \x20 PUTUS        dua-duanya terbuka (kabel/supply mati)\n\
                     \x20 ERROR_WIRING dua-duanya tertutup (cek wiring)",
                );
            }

            Tab::Dsp => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("DSP Audio — EQ, crossover, upmix 5.1");
                ui.label("Kontrol board DSP ESP32 (firmware esp32-dsp) lewat HTTP. Board DSP harus satu jaringan WiFi; alamat bawaan espscope-dsp.local.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("IP / host board DSP:");
                    ui.add(egui::TextEdit::singleline(&mut self.dsp_ip).desired_width(220.0));
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.dsp_busy, egui::Button::new("🔌 Konek / cek status")).clicked() {
                        self.dsp_busy = true;
                        let tx = self.tx.clone(); let ip = self.dsp_ip.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(Msg::DspResult(dsp_http(&ip, "GET", "/api/dsp/status", "")));
                        });
                    }
                    if self.dsp_busy { ui.weak("menghubungi board DSP…"); }
                });
                if !self.dsp_status.is_empty() { ui.label(&self.dsp_status); }
                ui.horizontal(|ui| {
                    ui.label("WiFi board DSP:");
                    let mut wifi_on = self.dsp.wifi_enabled;
                    let wifi_label = if wifi_on { "NYALA" } else { "MATI (default, audio senyap)" };
                    if ui.checkbox(&mut wifi_on, wifi_label).changed() {
                        if wifi_on {
                            self.dsp_status = "WiFi board DSP mati tidak bisa dinyalakan via HTTP — kirim serial 'WIFI ON' atau tahan tombol BOOT 3 detik di board, lalu Konek lagi.".into();
                        } else {
                            self.dsp_busy = true;
                            let tx = self.tx.clone(); let ip = self.dsp_ip.clone();
                            std::thread::spawn(move || {
                                let _ = tx.send(Msg::DspResult(dsp_http(&ip, "POST", "/api/dsp/set", "wifi=0")));
                            });
                            self.dsp.wifi_enabled = false;
                            self.dsp_status = "WiFi board DSP dimatikan. Nyalakan lagi via serial 'WIFI ON' / tahan BOOT 3 detik.".into();
                        }
                    }
                });
                ui.weak("Default WiFi DSP mati. Nyalakan: serial WIFI ON, atau tahan BOOT 3 detik. Matikan: toggle ini, serial WIFI OFF, atau BOOT 3 detik.");
                ui.separator();
                ui.horizontal(|ui| { ui.label("Volume (dB):");
                    ui.add(egui::Slider::new(&mut self.dsp.vol, -60.0..=0.0).suffix(" dB")); });
                for i in 0..5 {
                    let freq = [100, 400, 1000, 4000, 10000][i];
                    ui.horizontal(|ui| {
                        ui.label(format!("EQ band {} ({} Hz):", i + 1, freq));
                        ui.add(egui::Slider::new(&mut self.dsp.eq[i], -12.0..=12.0).suffix(" dB"));
                    });
                }
                ui.horizontal(|ui| { ui.label("Crossover:");
                    ui.checkbox(&mut self.dsp.xo_on, "aktif (split low/high)"); });
                ui.horizontal(|ui| { ui.label("Frekuensi crossover (Hz):");
                    ui.add(egui::Slider::new(&mut self.dsp.xo_freq, 40.0..=4000.0).logarithmic(true).suffix(" Hz")); });
                ui.horizontal(|ui| { ui.label("Limiter threshold (dB):");
                    ui.add(egui::Slider::new(&mut self.dsp.lim, -12.0..=0.0).suffix(" dB")); });
                ui.horizontal(|ui| { ui.label("Delay rear/surround (ms):");
                    ui.add(egui::Slider::new(&mut self.dsp.delay_rear, 0.0..=40.0).suffix(" ms")); });
                ui.horizontal(|ui| { ui.label("Mode upmix:");
                    ui.selectable_value(&mut self.dsp.upmix, false, "Stereo");
                    ui.selectable_value(&mut self.dsp.upmix, true, "Upmix 5.1"); });
                ui.weak("Mode 5.1 butuh 3 DAC PCM5102 / codec multichannel di board DSP; stereo cukup 1 DAC.");
                ui.separator();
                ui.strong("Kontrol 3 DAC PCM5102");
                for (i, nama) in ["DAC1 — FL/FR (depan)", "DAC2 — C/SUB (tengah/sub)", "DAC3 — SL/SR (surround)"].iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{nama} level (dB):"));
                        ui.add(egui::Slider::new(&mut self.dsp.dac_level[i], -30.0..=6.0).suffix(" dB"));
                        ui.checkbox(&mut self.dsp.dac_mute[i], "mute");
                    });
                }
                ui.weak("DAC1+DAC2 native (I2S0+I2S1, clock BCK/WS bersama). DAC3 belum native di satu ESP32 — level/mute tersimpan, output SL/SR butuh codec multichannel (PCM3168) atau ESP kedua.");
                ui.add_space(6.0);
                if ui.add_enabled(!self.dsp_busy, egui::Button::new("💾 Simpan ke board DSP")).clicked() {
                    self.dsp_busy = true;
                    let d = self.dsp.clone(); let ip = self.dsp_ip.clone(); let tx = self.tx.clone();
                    let body = format!("vol={:.1}&lim={:.1}&eq1={:.1}&eq2={:.1}&eq3={:.1}&eq4={:.1}&eq5={:.1}&xo_on={}&xo_freq={:.0}&delay={:.1}&delay_rear={:.1}&upmix={}",
                        d.vol, d.lim, d.eq[0], d.eq[1], d.eq[2], d.eq[3], d.eq[4],
                        if d.xo_on { 1 } else { 0 }, d.xo_freq, d.delay, d.delay_rear,
                        if d.upmix { 1 } else { 0 })
                        + &format!("&dac1_level={:.1}&dac2_level={:.1}&dac3_level={:.1}&dac1_mute={}&dac2_mute={}&dac3_mute={}",
                            d.dac_level[0], d.dac_level[1], d.dac_level[2],
                            d.dac_mute[0] as u8, d.dac_mute[1] as u8, d.dac_mute[2] as u8);
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::DspResult(dsp_http(&ip, "POST", "/api/dsp/set", &body)));
                    });
                }
                });
            }
            Tab::Alert => {
              egui::ScrollArea::vertical().id_salt("alert-page").auto_shrink([false,false]).show(ui, |ui| {
                ui.heading("Alert — Telegram bot");
                ui.label("Alert push ke bot Telegram: perubahan status, GPIO/relay, dan sensor melewati ambang. Semua pengaturan Telegram ada di tab ini.");
                ui.add_space(6.0);
                // ringkasan konfigurasi saat ini (dari form di bawah)
                let cfg_summary = format!(
                    "Ringkasan: board {} · token {} · chat ID {} · pin GPIO dipantau {} · sensor {} {} {}",
                    if self.board_name.trim().is_empty() { "(belum terdeteksi)" } else { self.board_name.trim() },
                    if self.tg_token.trim().is_empty() { "(belum diisi)" } else { "terisi" },
                    if self.tg_chat.trim().is_empty() { "(belum diisi)" } else { self.tg_chat.trim() },
                    self.tg_gpio_pin.trim(), self.tg_sensor_bind,
                    self.tg_sensor_op, self.tg_sensor_val.trim());
                ui.strong(cfg_summary);
                if !self.tg_status.is_empty() {
                    ui.monospace(format!("Status terakhir: {}", self.tg_status));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Koneksi ke board:");
                    ui.selectable_value(&mut self.live_usb, true, "USB serial");
                    ui.selectable_value(&mut self.live_usb, false, "WiFi (HTTP)");
                    if self.live_usb {
                        ui.label("Port:");
                        egui::ComboBox::from_id_salt("alert-port")
                            .selected_text(if self.port.is_empty() { "(tidak ada)" } else { &self.port })
                            .show_ui(ui, |ui| {
                                for p in self.ports.clone() {
                                    ui.selectable_value(&mut self.port, p.clone(), p);
                                }
                            });
                        if ui.button("Refresh").clicked() {
                            self.refresh_ports();
                        }
                    } else {
                        ui.label("IP ESP32:");
                        self.ip_field(ui, 140.0);
                    }
                });
                ui.add_space(12.0);
                ui.separator();
                ui.heading("✈️ Telegram — alert push ke bot");
                ui.weak("Buat bot via @BotFather (dapat token), chat ID dari @userinfobot atau getUpdates. Token jangan dibagikan ke siapa pun. Alert terkirim otomatis saat status berubah; board harus konek WiFi internet.");
                ui.horizontal(|ui| {
                    ui.label("Bot token:");
                    ui.add(egui::TextEdit::singleline(&mut self.tg_token).password(true).desired_width(320.0));
                });
                ui.weak("Placeholder: {panel} {status} {status_lama} {ip} {rssi} {uptime} {sensor.temp} {sensor.hum} {sensor.press} {no} {nc} {heap} {pin} {nilai} {ambang}");
                ui.horizontal(|ui| {
                    ui.label("Template status:");
                    ui.add(egui::TextEdit::multiline(&mut self.tg_tpl_status).desired_width(420.0).desired_rows(2));
                });
                ui.horizontal(|ui| {
                    ui.label("Template test:");
                    ui.add(egui::TextEdit::multiline(&mut self.tg_tpl_test).desired_width(420.0).desired_rows(2));
                });
                ui.horizontal(|ui| {
                    ui.label("Template GPIO/relay:");
                    ui.add(egui::TextEdit::multiline(&mut self.tg_tpl_gpio).desired_width(420.0).desired_rows(1));
                    ui.label("Pin dipantau (-1=mati):");
                    ui.add(egui::TextEdit::singleline(&mut self.tg_gpio_pin).desired_width(50.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Template sensor:");
                    ui.add(egui::TextEdit::multiline(&mut self.tg_tpl_sensor).desired_width(420.0).desired_rows(1));
                });
                ui.horizontal(|ui| {
                    ui.label("Sensor:");
                    egui::ComboBox::from_id_salt("tg-sensor-bind")
                        .selected_text(self.tg_sensor_bind.clone())
                        .show_ui(ui, |ui| {
                            for b in ["temp", "hum", "press"] {
                                ui.selectable_value(&mut self.tg_sensor_bind, b.into(), b);
                            }
                        });
                    egui::ComboBox::from_id_salt("tg-sensor-op")
                        .selected_text(self.tg_sensor_op.clone())
                        .show_ui(ui, |ui| {
                            for op in [">", "<"] {
                                ui.selectable_value(&mut self.tg_sensor_op, op.into(), op);
                            }
                        });
                    ui.label("Ambang:");
                    ui.add(egui::TextEdit::singleline(&mut self.tg_sensor_val).desired_width(70.0));
                    ui.weak("Alert sensor: hysteresis + cooldown 5 menit anti-spam.");
                });
                ui.horizontal(|ui| {
                    ui.label("Chat ID:");
                    ui.add(egui::TextEdit::singleline(&mut self.tg_chat).desired_width(200.0));
                    if ui.button("Simpan semua ke board").clicked() {
                        if self.tg_token.trim().is_empty() || self.tg_chat.trim().is_empty() {
                            self.tg_status = "Isi token dan chat ID dulu.".into();
                        } else if self.live_usb {
                            self.tg_status = "menyimpan semua via USB …".into();
                            let esc = |t: &str| t.replace('\t', " ").replace('\n', "\\n");
                            let cmd = format!("TGALL\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                                self.tg_token.trim(), self.tg_chat.trim(),
                                esc(&self.tg_tpl_status), esc(&self.tg_tpl_test),
                                esc(&self.tg_tpl_gpio), esc(&self.tg_tpl_sensor),
                                self.tg_gpio_pin.trim(), self.tg_sensor_bind,
                                self.tg_sensor_op, self.tg_sensor_val.trim());
                            self.serial_cmd(cmd, 3);
                        } else {
                            self.tg_status = "menyimpan semua via WiFi …".into();
                            let body = format!("token={}&chat_id={}&tpl_status={}&tpl_test={}&tpl_gpio={}&tpl_sensor={}&gpio_pin={}&sensor_bind={}&sensor_op={}&sensor_val={}",
                                urlencode(self.tg_token.trim()), urlencode(self.tg_chat.trim()),
                                urlencode(&self.tg_tpl_status), urlencode(&self.tg_tpl_test),
                                urlencode(&self.tg_tpl_gpio), urlencode(&self.tg_tpl_sensor),
                                urlencode(self.tg_gpio_pin.trim()), urlencode(&self.tg_sensor_bind),
                                urlencode(&self.tg_sensor_op), urlencode(self.tg_sensor_val.trim()));
                            self.http_req("POST", "/api/telegram", body);
                        }
                    }
                    if ui.add(egui::Button::new("🔔 Kirim pesan test dari ESP32").min_size(egui::vec2(220.0, 32.0))).clicked() {
                        self.tg_status = "mengirim pesan test …".into();
                        if self.live_usb {
                            self.serial_cmd("TGTEST".into(), 15);
                        } else {
                            self.http_req("POST", "/api/telegram/test", String::new());
                        }
                    }
                    if ui.button("Cek status").clicked() {
                        if self.live_usb {
                            self.serial_cmd("TGSTATUS".into(), 3);
                        } else {
                            self.http_req("GET", "/api/telegram", String::new());
                        }
                    }
                });
                if !self.tg_status.is_empty() {
                    ui.monospace(&self.tg_status);
                }
                ui.weak("Hasil tampil di log di bawah (TELEGRAM_SAVED / TGTEST_OK / TGTEST_FAIL …).");
                ui.add_space(10.0);
                ui.separator();
                ui.strong("Hasil / log:");
                egui::ScrollArea::vertical()
                    .id_salt("alert-log")
                    .max_height(200.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for l in &self.live_log {
                            ui.monospace(l);
                        }
                        for l in self.log.iter().rev().take(12).rev() {
                            ui.monospace(l);
                        }
                    });
              });
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([760.0, 560.0])
            .with_title("ESPScope — ESP32"),
        ..Default::default()
    };
    eframe::run_native(
        "spd-monitor",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}

// ---------- impor layout dari board ----------
struct ImportedLayout {
    screens: Vec<Vec<LayoutWidget>>,
    names: Vec<String>,
    theme: String,
    bg: String,
    warnings: usize,
}

#[derive(Clone, Debug)]
enum JVal { Null, Bool(bool), Num(f64), Str(String), Arr(Vec<JVal>), Obj(Vec<(String, JVal)>) }
impl JVal {
    fn get(&self, k: &str) -> Option<&JVal> {
        if let JVal::Obj(m) = self { m.iter().find(|(key, _)| key == k).map(|(_, v)| v) } else { None }
    }
    fn as_str(&self) -> Option<&str> { if let JVal::Str(s) = self { Some(s) } else { None } }
    fn as_f32(&self) -> Option<f32> { if let JVal::Num(n) = self { Some(*n as f32) } else { None } }
    fn as_arr(&self) -> Option<&Vec<JVal>> { if let JVal::Arr(a) = self { Some(a) } else { None } }
}

struct JParser<'a> { b: &'a [u8], i: usize }
impl<'a> JParser<'a> {
    fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() { self.i += 1; } }
    fn parse(&mut self) -> Result<JVal, String> {
        self.ws();
        let v = self.value()?;
        self.ws();
        if self.i != self.b.len() { return Err(format!("sisa data di posisi {}", self.i)); }
        Ok(v)
    }
    fn value(&mut self) -> Result<JVal, String> {
        self.ws();
        match self.b.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut m = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') { self.i += 1; return Ok(JVal::Obj(m)); }
                loop {
                    self.ws();
                    let k = match self.value()? { JVal::Str(s) => s, _ => return Err("kunci objek bukan string".into()) };
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') { return Err("diharapkan ':'".into()); }
                    self.i += 1;
                    let v = self.value()?;
                    m.push((k, v));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => { self.i += 1; }
                        Some(b'}') => { self.i += 1; break; }
                        _ => return Err("diharapkan ',' atau '}'".into()),
                    }
                }
                Ok(JVal::Obj(m))
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') { self.i += 1; return Ok(JVal::Arr(a)); }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => { self.i += 1; }
                        Some(b']') => { self.i += 1; break; }
                        _ => return Err("diharapkan ',' atau ']'".into()),
                    }
                }
                Ok(JVal::Arr(a))
            }
            Some(b'"') => Ok(JVal::Str(self.string()?)),
            Some(b't') => { self.lit("true")?; Ok(JVal::Bool(true)) }
            Some(b'f') => { self.lit("false")?; Ok(JVal::Bool(false)) }
            Some(b'n') => { self.lit("null")?; Ok(JVal::Null) }
            Some(_) => self.number(),
            None => Err("JSON kosong/terpotong".into()),
        }
    }
    fn lit(&mut self, s: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(s.as_bytes()) { self.i += s.len(); Ok(()) }
        else { Err(format!("literal tidak valid di posisi {}", self.i)) }
    }
    fn number(&mut self) -> Result<JVal, String> {
        let start = self.i;
        while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') { self.i += 1; }
        std::str::from_utf8(&self.b[start..self.i]).ok()
            .and_then(|t| t.parse::<f64>().ok())
            .map(JVal::Num)
            .ok_or_else(|| format!("angka tidak valid di posisi {start}"))
    }
    fn string(&mut self) -> Result<String, String> {
        // self.b[self.i] == '"'
        self.i += 1;
        let mut out = String::new();
        loop {
            match self.b.get(self.i) {
                None => return Err("string tidak tertutup".into()),
                Some(b'"') => { self.i += 1; break; }
                Some(b'\\') => {
                    self.i += 1;
                    match self.b.get(self.i) {
                        Some(b'n') => out.push('\n'),
                        Some(b'r') => out.push('\r'),
                        Some(b't') => out.push('\t'),
                        Some(b'b') => out.push('\u{8}'),
                        Some(b'f') => out.push('\u{c}'),
                        Some(b'u') => {
                            let hex = |p: &JParser| -> Result<u32, String> {
                                let h = p.b.get(p.i + 1..p.i + 5).ok_or("escape \\u terpotong")?;
                                u32::from_str_radix(std::str::from_utf8(h).map_err(|_| "escape \\u rusak")?, 16)
                                    .map_err(|_| "escape \\u rusak".to_string())
                            };
                            let mut cp = hex(self)?;
                            self.i += 4;
                            if (0xD800..0xDC00).contains(&cp)
                                && self.b.get(self.i + 1) == Some(&b'\\')
                                && self.b.get(self.i + 2) == Some(&b'u') {
                                self.i += 2;
                                let lo = hex(self)?;
                                self.i += 4;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.saturating_sub(0xDC00));
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        Some(&c) => out.push(c as char),
                        None => return Err("escape terpotong".into()),
                    }
                    self.i += 1;
                }
                Some(_) => {
                    // salin satu char UTF-8 utuh
                    let rest = std::str::from_utf8(&self.b[self.i..]).map_err(|_| "UTF-8 rusak")?;
                    let ch = rest.chars().next().ok_or("string terpotong")?;
                    out.push(ch);
                    self.i += ch.len_utf8();
                }
            }
        }
        Ok(out)
    }
}

fn parse_widget(v: &JVal, warnings: &mut usize) -> LayoutWidget {
    let kind_raw = v.get("type").and_then(|t| t.as_str()).unwrap_or("text");
    let known = ["text", "value", "clock", "gauge", "button", "switch"];
    let kind = if known.contains(&kind_raw) { kind_raw } else { *warnings += 1; "text" };
    let mut w = lw(
        kind,
        v.get("label").and_then(|t| t.as_str()).unwrap_or(""),
        v.get("bind").and_then(|t| t.as_str()).unwrap_or(""),
        v.get("x").and_then(|t| t.as_f32()).unwrap_or(10.0),
        v.get("y").and_then(|t| t.as_f32()).unwrap_or(10.0),
        v.get("w").and_then(|t| t.as_f32()).unwrap_or(140.0),
        v.get("h").and_then(|t| t.as_f32()).unwrap_or(52.0),
    );
    if !known.contains(&kind_raw) && w.label.is_empty() {
        w.label = format!("({kind_raw}?)");
    }
    w.min = v.get("min").and_then(|t| t.as_f32()).unwrap_or(0.0);
    w.max = v.get("max").and_then(|t| t.as_f32()).unwrap_or(100.0);
    w.unit = v.get("unit").and_then(|t| t.as_str()).unwrap_or("").into();
    w.font_size = v.get("font_size").and_then(|t| t.as_f32()).unwrap_or(0.0) as i32;
    for (key, dst) in [("color", &mut w.color), ("bg_color", &mut w.bg_color), ("accent", &mut w.accent)] {
        if let Some(c) = v.get(key).and_then(|t| t.as_str()) {
            if hex_color(c).is_some() { *dst = c.trim().into(); }
        }
    }
    if let Some(a) = v.get("action") {
        if let Some(name) = a.get("action").and_then(|t| t.as_str()) {
            w.action = name.into();
            w.action_target = a.get("target").and_then(|t| t.as_str())
                .or_else(|| a.get("topic").and_then(|t| t.as_str()))
                .unwrap_or("").into();
            if let Some(pin) = a.get("pin").and_then(|t| t.as_f32()) { w.action_pin = pin as i32; }
            if let Some(val) = a.get("value").and_then(|t| t.as_f32()) { w.action_value = val as i32; }
        } else if matches!(a.get("backlight"), Some(JVal::Bool(true))) {
            w.action = "backlight.toggle".into(); // format lama v1
        }
    }
    if w.kind == "switch" && w.action.is_empty() { w.action = "gpio.toggle".into(); }
    w
}

fn parse_layout_json(text: &str) -> Result<ImportedLayout, String> {
    let root = JParser { b: text.as_bytes(), i: 0 }.parse()?;
    let theme = root.get("theme").and_then(|t| t.as_str()).unwrap_or("dark").to_string();
    let bg = root.get("bg_color").and_then(|t| t.as_str())
        .filter(|c| hex_color(c).is_some()).unwrap_or("").to_string();
    let mut warnings = 0usize;
    let (screens, names) = if let Some(arr) = root.get("screens").and_then(|t| t.as_arr()) {
        if arr.is_empty() { return Err("layout board tidak punya screen".into()); }
        let mut screens = Vec::new();
        let mut names = Vec::new();
        for (i, sc) in arr.iter().enumerate() {
            names.push(sc.get("name").and_then(|t| t.as_str())
                .or_else(|| sc.get("id").and_then(|t| t.as_str()))
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Screen {}", i + 1)));
            let widgets = sc.get("widgets").and_then(|t| t.as_arr())
                .map(|ws| ws.iter().map(|w| parse_widget(w, &mut warnings)).collect())
                .unwrap_or_default();
            screens.push(widgets);
        }
        (screens, names)
    } else if let Some(ws) = root.get("widgets").and_then(|t| t.as_arr()) {
        (vec![ws.iter().map(|w| parse_widget(w, &mut warnings)).collect()],
         vec!["Utama".into()])
    } else {
        return Err("format layout tidak dikenal (tidak ada screens/widgets)".into());
    };
    Ok(ImportedLayout { screens, names, theme, bg, warnings })
}

fn fetch_layout(ip: &str) -> Result<ImportedLayout, String> {
    let sa: std::net::SocketAddr = format!("{ip}:80").parse()
        .map_err(|_| format!("IP tidak valid: {ip}"))?;
    let mut st = TcpStream::connect_timeout(&sa, Duration::from_secs(3))
        .map_err(|e| format!("gagal konek {ip}: {e}"))?;
    let _ = st.set_read_timeout(Some(Duration::from_secs(4)));
    let req = format!("GET /layout HTTP/1.0\r\nHost: {ip}\r\nConnection: close\r\n\r\n");
    st.write_all(req.as_bytes()).map_err(|e| format!("gagal kirim request: {e}"))?;
    let mut body = String::new();
    st.read_to_string(&mut body).map_err(|e| format!("gagal baca respon: {e}"))?;
    let (head, json) = body.split_once("\r\n\r\n").ok_or("respon board tidak valid")?;
    if !head.contains(" 200") {
        return Err(format!("board balas: {}", head.lines().next().unwrap_or("?")));
    }
    parse_layout_json(json.trim())
}

#[cfg(test)]
mod layout_import_tests {
    use super::*;

    #[test]
    fn parse_v2_switch_colors_font() {
        let j = r##"{"version":2,"theme":"light","bg_color":"#101820","screens":[
          {"id":"utama","name":"Utama","widgets":[
            {"type":"switch","x":220,"y":10,"w":45,"h":52,"label":"pompa","font_size":14,
             "color":"#ffffff","bg_color":"#223344","accent":"#22cc88",
             "action":{"action":"gpio.toggle","pin":4}},
            {"type":"gauge","x":10,"y":44,"w":145,"h":76,"label":"Suhu","bind":"sensor.temp",
             "min":0,"max":50,"unit":"C"},
            {"type":"button","x":10,"y":192,"w":145,"h":40,"label":"Layar",
             "action":{"action":"screen.goto","target":"sensor"}},
            {"type":"chart","x":0,"y":0,"w":100,"h":40,"label":"Grafik"}
          ]},
          {"id":"sensor","name":"Sensor","widgets":[]}
        ],"automations":[]}"##;
        let imp = parse_layout_json(j).unwrap();
        assert_eq!(imp.theme, "light");
        assert_eq!(imp.bg, "#101820");
        assert_eq!(imp.names, vec!["Utama", "Sensor"]);
        assert_eq!(imp.warnings, 1); // chart -> text
        let sw = &imp.screens[0][0];
        assert_eq!(sw.kind, "switch");
        assert_eq!(sw.label, "pompa");
        assert_eq!(sw.action_pin, 4);
        assert_eq!(sw.font_size, 14);
        assert_eq!(sw.color, "#ffffff");
        assert_eq!(sw.accent, "#22cc88");
        let g = &imp.screens[0][1];
        assert_eq!((g.min, g.max, g.unit.as_str()), (0.0, 50.0, "C"));
        assert_eq!(imp.screens[0][2].action_target, "sensor");
        assert_eq!(imp.screens[0][3].kind, "text");
    }

    #[test]
    fn parse_v1_widgets() {
        let j = r#"{"theme":"dark","widgets":[
          {"type":"value","x":10,"y":44,"w":300,"h":64,"label":"Status","bind":"spd.status"},
          {"type":"button","x":10,"y":180,"w":145,"h":48,"label":"BL","action":{"backlight":true}}
        ]}"#;
        let imp = parse_layout_json(j).unwrap();
        assert_eq!(imp.screens.len(), 1);
        assert_eq!(imp.screens[0][0].bind, "spd.status");
        assert_eq!(imp.screens[0][1].action, "backlight.toggle");
    }

    #[test]
    fn binding_catalog_parity() {
        // Setiap bind di katalog editor harus dikenal firmware (LCD bindText
        // + /display JS di src/main.cpp) dan punya nilai contoh preview.
        let fw = include_str!("../../src/main.cpp");
        let mut n = 0;
        for (_, items) in BINDINGS {
            for (b, _) in *items {
                n += 1;
                // gpio.N dinamis: firmware mem-parse prefix "gpio."
                assert!(fw.contains(&format!("\"{b}\""))
                        || (b.starts_with("gpio.") && fw.contains("\"gpio.\"")),
                    "bind {b} tidak ada di firmware src/main.cpp");
                assert!(!binding_sample(b, false, "", "").is_empty(),
                    "bind {b} tidak punya nilai contoh preview");
            }
        }
        assert_eq!(n, 57);
        // bind dinamis gpio.N
        assert!(fw.contains("gpioBindPin") && fw.contains("gpioPin"));
        assert_eq!(binding_sample("gpio.7", false, "", ""), "OFF");
    }

    #[test]
    fn switch_text_fit_45x52() {
        // widget 45x52, padding 6px/sisi -> lebar dalam 33px desain.
        // Ukur aproksimasi font bold: lebar ~0.55 * fs per karakter.
        let inner = 45.0 - 12.0;
        let meas = |t: &str, fs: f32| t.chars().count() as f32 * 0.55 * fs;
        // label "Pompa": base 52*0.24=12.48 -> menyusut sampai muat, tanpa ellipsis
        let fs = fit_font_size(12.48, 6.0, inner, |f| meas("Pompa", f));
        assert!(fs < 12.48 && fs >= 6.0 && meas("Pompa", fs) <= inner, "fs={fs}");
        assert_eq!(ellipsize_fit("Pompa", inner, |t| meas(t, fs)), "Pompa");
        // label "Lampu teras": mentok min 6px, baru ellipsis
        let fs2 = fit_font_size(12.48, 6.0, inner, |f| meas("Lampu teras", f));
        assert_eq!(fs2, 6.0);
        let disp = ellipsize_fit("Lampu teras", inner, |t| meas(t, fs2));
        assert!(disp.ends_with('\u{2026}') && meas(&disp, fs2) <= inner, "{disp}");
        // state "GPIO35 OFF": base 52*0.18=9.36 -> muat utuh tanpa ellipsis
        let fs3 = fit_font_size(9.36, 6.0, inner, |f| meas("GPIO35 OFF", f));
        assert!(fs3 >= 6.0 && meas("GPIO35 OFF", fs3) <= inner, "fs3={fs3}");
        assert_eq!(ellipsize_fit("GPIO35 OFF", inner, |t| meas(t, fs3)),
                   "GPIO35 OFF");
    }

    #[test]
    fn text_fit_right_edge_cases() {
        // Kasus screenshot: teks overflow tepi kanan widget.
        // Ukur aproksimasi font bold: lebar ~0.58 * fs per karakter.
        let meas = |t: &str, fs: f32| t.chars().count() as f32 * 0.58 * fs;
        // (teks, lebar widget, base font) — padding 6px/sisi di editor,
        // hasil harus muat <= 94% lebar dalam, utuh tanpa ellipsis.
        for (txt, ww, base) in [("ESPScope", 90.0f32, 20.0f32),
                                ("Surabaya", 145.0, 32.0),
                                ("Hujan lokal ringan", 145.0, 32.0)] {
            let inner = ww - 12.0;
            let fs = fit_font_size(base, 6.0, inner, |f| meas(txt, f));
            assert!(meas(txt, fs) <= inner * 0.94,
                    "{txt}: fs={fs} lebar={} > {}", meas(txt, fs), inner * 0.94);
            assert_eq!(ellipsize_fit(txt, inner, |t| meas(t, fs)), txt);
        }
    }

    #[test]
    fn roundtrip_build_parse() {
        let screens = vec![vec![{
            let mut w = lw("switch", "teras", "", 265.0, 10.0, 45.0, 52.0);
            w.action = "gpio.toggle".into();
            w.action_pin = 5;
            w.color = "#ff88cc".into();
            w
        }]];
        let json = build_layout_json("dark", "", &["Utama".into()], &screens);
        let imp = parse_layout_json(&json).unwrap();
        assert_eq!(imp.screens[0][0].label, "teras");
        assert_eq!(imp.screens[0][0].action_pin, 5);
        assert_eq!(imp.screens[0][0].color, "#ff88cc");
    }
}
