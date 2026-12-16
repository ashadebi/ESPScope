// SPD Monitor - ESP32-S3 N8R2 + modul PC817 2 channel
// Wiring sisi ESP32: OUT1 modul -> GPIO18 (kontak NO), OUT2 -> GPIO17 (kontak NC; GPIO19/20 = USB di S3)
//                    VCC modul -> 3V3, GND modul -> GND
// Kontak tertutup = OUT LOW. Sehat: NO terbuka, NC tertutup.
// Rusak: NO tertutup, NC terbuka. Kabel putus/supply mati: dua-duanya terbuka.
#include <Arduino.h>
#include <WiFi.h>
#include <WebServer.h>
#include <Preferences.h>
#include <HTTPClient.h>
#include <HTTPUpdateServer.h>
#include <DHT.h>
#include <OneWire.h>
#include <DallasTemperature.h>
#include <Wire.h>
#include <Adafruit_BME280.h>
#include <PubSubClient.h>

static const int PIN_NO = 18;
static const int PIN_NC = 17;  // GPIO19/20 dipakai USB native S3
static const char* AP_SSID = "SPD-Monitor";

WebServer server(80);
HTTPUpdateServer updater;
Preferences prefs;

String cfgSsid, cfgPass, cfgName, cfgWebhook;
static float sensorTemp = NAN, sensorHum = NAN, sensorPress = NAN;
String state = "BOOT", prevState = "";
bool noClosed = false, ncClosed = false;
uint32_t stateSince = 0, bootMs = 0;
String logBuf;

static String uptimeStr() {
  uint32_t s = (millis() - bootMs) / 1000;
  char b[32];
  snprintf(b, sizeof(b), "%lud %02lu:%02lu:%02lu",
           (unsigned long)(s / 86400), (unsigned long)((s / 3600) % 24),
           (unsigned long)((s / 60) % 60), (unsigned long)(s % 60));
  return String(b);
}

static void addLog(const String& m) {
  logBuf = "[" + uptimeStr() + "] " + m + "\n" + logBuf;
  if (logBuf.length() > 4000) logBuf = logBuf.substring(0, 4000);
  Serial.println(m);
}

static String computeState() {
  if (!noClosed && ncClosed) return "SEHAT";
  if (noClosed && !ncClosed) return "RUSAK";
  if (!noClosed && !ncClosed) return "PUTUS";
  return "ERROR_WIRING";
}

static void sendWebhook(const String& st) {
  if (cfgWebhook.isEmpty() || WiFi.status() != WL_CONNECTED) return;
  HTTPClient http;
  http.begin(cfgWebhook);
  http.addHeader("Content-Type", "application/json");
  String body = "{\"panel\":\"" + cfgName + "\",\"status\":\"" + st +
                "\",\"no_closed\":" + (noClosed ? "true" : "false") +
                ",\"nc_closed\":" + (ncClosed ? "true" : "false") + "}";
  int code = http.POST(body);
  addLog("webhook -> " + String(code));
  http.end();
}

static String jsonStatus() {
  String j = "{";
  j += "\"panel\":\"" + cfgName + "\",";
  j += "\"status\":\"" + state + "\",";
  j += "\"no_closed\":" + String(noClosed ? "true" : "false") + ",";
  j += "\"nc_closed\":" + String(ncClosed ? "true" : "false") + ",";
  j += "\"gpio18\":" + String(digitalRead(PIN_NO)) + ",";
  j += "\"gpio17\":" + String(digitalRead(PIN_NC)) + ",";
  j += "\"uptime\":\"" + uptimeStr() + "\",";
  j += "\"wifi\":\"" + String(WiFi.status() == WL_CONNECTED ? WiFi.SSID() : String("(AP saja)")) + "\",";
  j += "\"ip\":\"" + (WiFi.status() == WL_CONNECTED ? WiFi.localIP().toString() : WiFi.softAPIP().toString()) + "\",";
  j += "\"rssi\":" + String(WiFi.status() == WL_CONNECTED ? WiFi.RSSI() : 0) + ",";
  j += "\"free_heap\":" + String(ESP.getFreeHeap());
  j += "}";
  return j;
}

static const char PAGE[] PROGMEM = R"HTML(<!doctype html><html lang="id"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>SPD Monitor</title><style>
body{font-family:system-ui,sans-serif;background:#0f172a;color:#e2e8f0;margin:0;padding:20px}
.card{max-width:560px;margin:auto;background:#1e293b;border-radius:16px;padding:24px}
h1{font-size:20px;margin:0 0 4px}.sub{color:#94a3b8;font-size:13px;margin-bottom:20px}
.big{font-size:42px;font-weight:800;text-align:center;padding:28px 0;border-radius:12px;background:#0f172a}
.sehat{color:#4ade80}.rusak{color:#f87171}.putus{color:#fbbf24}.error{color:#f472b6}
table{width:100%;border-collapse:collapse;margin-top:16px}td{padding:8px 4px;border-bottom:1px solid #334155}
td:last-child{text-align:right;font-weight:600}
a{color:#38bdf8}pre{background:#0f172a;padding:12px;border-radius:8px;overflow:auto;font-size:12px;max-height:180px}
</style></head><body><div class="card">
<h1>SPD Monitor</h1><div class="sub" id="panel">-</div>
<div class="big" id="status">...</div>
<table>
<tr><td>Kontak NO (GPIO18)</td><td id="no">-</td></tr>
<tr><td>Kontak NC (GPIO17)</td><td id="nc">-</td></tr>
<tr><td>WiFi / IP</td><td id="wifi">-</td></tr>
<tr><td>Uptime</td><td id="up">-</td></tr>
</table>
<p><a href="/config">Pengaturan WiFi &amp; webhook</a> · <a href="/update">Update firmware (OTA)</a></p>
<pre id="log"></pre></div>
<script>
async function tick(){
 try{
  const s=await (await fetch('/api/status')).json();
  document.getElementById('panel').textContent=s.panel;
  const el=document.getElementById('status');el.textContent=s.status;
  el.className='big '+(s.status=='SEHAT'?'sehat':s.status=='RUSAK'?'rusak':s.status=='PUTUS'?'putus':'error');
  document.getElementById('no').textContent=s.no_closed?'TERTUTUP':'terbuka';
  document.getElementById('nc').textContent=s.nc_closed?'TERTUTUP':'terbuka';
  document.getElementById('wifi').textContent=s.wifi+' / '+s.ip;
  document.getElementById('up').textContent=s.uptime;
  document.getElementById('log').textContent=await (await fetch('/api/log')).text();
 }catch(e){}
}
tick();setInterval(tick,2000);
</script></body></html>)HTML";

static String configPage() {
  String h = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>";
  h += "<body style='font-family:system-ui;background:#0f172a;color:#e2e8f0;padding:20px'>";
  h += "<h2>Pengaturan SPD Monitor</h2><form method=POST action=/save>";
  h += "Nama panel<br><input name=name value='" + cfgName + "' style='width:100%;padding:8px'><br><br>";
  h += "SSID WiFi<br><input name=ssid value='" + cfgSsid + "' style='width:100%;padding:8px'><br><br>";
  h += "Password WiFi<br><input name=pass type=password style='width:100%;padding:8px' placeholder='(kosongkan = tetap)'><br><br>";
  h += "Webhook URL (POST JSON saat status berubah, opsional)<br><input name=hook value='" + cfgWebhook + "' style='width:100%;padding:8px'><br><br>";
  h += "<button style='padding:10px 20px'>Simpan &amp; restart</button></form>";
  h += "<p><a style='color:#38bdf8' href=/>Kembali</a></p></body>";
  return h;
}

// ================= LCD + PanelForge (MicroGUI-style) =================
// Aktif bila build env *-lcd-* (WITH_LCD). Tanpa LCD terpasang pun aman:
// firmware tetap jalan, gambar dikirim ke SPI yang kosong.
// Pin LCD SPI: MOSI 11, SCLK 12, MISO 13, CS 10, DC 14, RST 21, BL 48
// Touch: XPT2046 resistif SPI (T_CS GPIO15, T_IRQ GPIO7 opsional, bus SPI
// bersama LCD) — modul ILI9341 2.8" umum. Fallback CST816 I2C SDA8 SCL9.
// Layout dari editor PanelForge dikirim POST /layout (JSON), disimpan
// di LittleFS, dirender ulang tiap 2 detik / saat status berubah.
// Bind tersedia: spd.status, spd.no, spd.nc, time.hhmm, board.temp,
// board.heap, wifi.ip, wifi.rssi
static bool gpioAllowed(int pin);
static String mqttPublishTo(const String& topic, const String& payload);
#ifdef WITH_LCD
#include <TFT_eSPI.h>
#include <ArduinoJson.h>
#include <LittleFS.h>
#include <Wire.h>
#include <time.h>

static TFT_eSPI tft = TFT_eSPI();
static String layoutJson;
static bool blOn = true;
static int layoutScreenIdx = 0;  // screen aktif (layout v2 multi-screen)
static const int PIN_BL = 48;

static const char DEFAULT_LAYOUT[] PROGMEM = R"JSON(
{"device":"esp32s3-n8r2-lcd","screen":"SPD","theme":"dark","widgets":[
 {"type":"text","x":10,"y":8,"w":300,"h":28,"label":"SPD Monitor"},
 {"type":"value","x":10,"y":44,"w":300,"h":64,"label":"Status SPD","bind":"spd.status"},
 {"type":"value","x":10,"y":118,"w":145,"h":52,"label":"Kontak NO","bind":"spd.no"},
 {"type":"value","x":165,"y":118,"w":145,"h":52,"label":"Kontak NC","bind":"spd.nc"},
 {"type":"clock","x":10,"y":180,"w":145,"h":48,"bind":"time.hhmm"},
 {"type":"value","x":165,"y":180,"w":145,"h":48,"label":"IP","bind":"wifi.ip"}
]})JSON";

static String bindText(const String& bind) {
  if (bind == "spd.status") return state;
  if (bind == "spd.no") return noClosed ? "TERTUTUP" : "terbuka";
  if (bind == "spd.nc") return ncClosed ? "TERTUTUP" : "terbuka";
  if (bind == "wifi.ip")
    return WiFi.status() == WL_CONNECTED ? WiFi.localIP().toString()
                                         : WiFi.softAPIP().toString();
  if (bind == "wifi.rssi")
    return String(WiFi.status() == WL_CONNECTED ? WiFi.RSSI() : 0) + " dBm";
  if (bind == "board.temp") return String(temperatureRead(), 0) + "C";
  if (bind == "sensor.temp") return isnan(sensorTemp) ? String("--C") : String(sensorTemp, 1) + "C";
  if (bind == "sensor.hum") return isnan(sensorHum) ? String("--%") : String(sensorHum, 0) + "%";
  if (bind == "sensor.press") return isnan(sensorPress) ? String("--hPa") : String(sensorPress, 0) + "hPa";
  if (bind == "board.heap")
    return String((int)(100.0f * ESP.getFreeHeap() / ESP.getHeapSize())) + "%";
  if (bind == "time.hhmm") {
    struct tm t;
    if (!getLocalTime(&t, 10)) return "--:--";
    char b[8];
    strftime(b, sizeof(b), "%H:%M", &t);
    return String(b);
  }
  return "-";
}

static float bindNum(const String& bind) {
  if (bind == "board.heap")
    return 100.0f * ESP.getFreeHeap() / ESP.getHeapSize();
  if (bind == "board.temp") return temperatureRead();
  if (bind == "sensor.temp") return isnan(sensorTemp) ? 0 : sensorTemp;
  if (bind == "sensor.hum") return isnan(sensorHum) ? 0 : sensorHum;
  if (bind == "sensor.press") return isnan(sensorPress) ? 0 : sensorPress;
  if (bind == "wifi.rssi")
    return WiFi.status() == WL_CONNECTED ? WiFi.RSSI() : 0;
  return 0;
}

static uint16_t statusColor565() {
  if (state == "SEHAT") return TFT_GREEN;
  if (state == "RUSAK") return TFT_RED;
  if (state == "PUTUS") return TFT_YELLOW;
  return TFT_MAGENTA;
}

// Layout v2: {"version":2,"theme":..,"screens":[{"id","name","widgets":[...]}],
// "automations":[...]}. v1 {"widgets":[...]} = satu screen (kompatibel mundur).
static int layoutScreenCount(JsonDocument& doc) {
  JsonArray screens = doc["screens"].as<JsonArray>();
  if (!screens.isNull() && screens.size() > 0) return (int)screens.size();
  return 1;
}
static JsonArray layoutCurrentWidgets(JsonDocument& doc) {
  JsonArray screens = doc["screens"].as<JsonArray>();
  if (!screens.isNull() && screens.size() > 0) {
    if (layoutScreenIdx < 0) layoutScreenIdx = 0;
    if (layoutScreenIdx >= (int)screens.size())
      layoutScreenIdx = (int)screens.size() - 1;
    return screens[layoutScreenIdx]["widgets"].as<JsonArray>();
  }
  layoutScreenIdx = 0;
  return doc["widgets"].as<JsonArray>();
}
static bool layoutWidgetsValid(JsonArray widgets, String& err) {
  if (widgets.isNull()) { err = "widgets bukan array"; return false; }
  if (widgets.size() > 64) { err = "widget > 64 per screen"; return false; }
  for (JsonObject w : widgets) {
    int x = w["x"] | -1, y = w["y"] | -1, ww = w["w"] | 0, hh = w["h"] | 0;
    if (x < 0 || y < 0 || ww <= 0 || hh <= 0 || x + ww > 320 || y + hh > 240) {
      err = "widget di luar batas 320x240";
      return false;
    }
  }
  return true;
}
static bool layoutValid(JsonDocument& doc, String& err) {
  if (!doc.is<JsonObject>()) { err = "root bukan object"; return false; }
  JsonArray screens = doc["screens"].as<JsonArray>();
  if (!screens.isNull()) {
    if (screens.size() == 0 || screens.size() > 16) {
      err = "screens harus 1..16"; return false;
    }
    for (JsonObject sc : screens)
      if (!layoutWidgetsValid(sc["widgets"].as<JsonArray>(), err)) return false;
    return true;
  }
  return layoutWidgetsValid(doc["widgets"].as<JsonArray>(), err);
}

static void renderLayout() {
  JsonDocument doc;
  if (deserializeJson(doc, layoutJson)) {
    tft.fillScreen(TFT_BLACK);
    tft.setTextColor(TFT_RED, TFT_BLACK);
    tft.drawString("layout JSON rusak", 10, 10, 2);
    return;
  }
  String theme = doc["theme"] | "dark";
  uint16_t bg = theme == "light" ? TFT_WHITE : 0x10A2;
  uint16_t panel = theme == "light" ? 0xDEFB : 0x2124;
  uint16_t fg = theme == "light" ? TFT_BLACK : TFT_WHITE;
  uint16_t accent = 0x2D7F;
  tft.fillScreen(bg);
  for (JsonObject w : layoutCurrentWidgets(doc)) {
    String type = w["type"] | "text";
    int x = w["x"] | 0, y = w["y"] | 0, ww = w["w"] | 100, hh = w["h"] | 40;
    String label = w["label"] | "";
    String bind = w["bind"] | "";
    tft.fillRoundRect(x, y, ww, hh, 6, panel);
    if (!label.isEmpty()) {
      tft.setTextColor(accent, panel);
      tft.drawString(label, x + 8, y + 5, 2);
    }
    if (type == "gauge") {
      float mn = w["min"] | 0, mx = w["max"] | 100;
      float v = bindNum(bind);
      float frac = mx > mn ? (v - mn) / (mx - mn) : 0;
      if (frac < 0) frac = 0;
      if (frac > 1) frac = 1;
      tft.drawRoundRect(x + 8, y + hh - 22, ww - 16, 12, 4, fg);
      tft.fillRoundRect(x + 9, y + hh - 21, (int)((ww - 18) * frac), 10, 4, accent);
      tft.setTextColor(fg, panel);
      tft.drawString(bindText(bind), x + 8, y + 24, 4);
    } else if (type == "button") {
      tft.setTextColor(fg, panel);
      tft.drawCentreString(label.isEmpty() ? "Button" : label, x + ww / 2,
                           y + hh / 2 - 10, 4);
    } else {
      String val = bind.isEmpty() ? label : bindText(bind);
      uint16_t c = (bind == "spd.status") ? statusColor565() : fg;
      tft.setTextColor(c, panel);
      int font = (type == "clock" || bind == "spd.status") ? 6 : 4;
      if (tft.textWidth(val, font) > ww - 12) font = 4;
      if (tft.textWidth(val, font) > ww - 12) font = 2;
      tft.drawString(val, x + 8, y + (label.isEmpty() ? 8 : 24), font);
    }
  }
}

static void lcdSetup() {
  pinMode(PIN_BL, OUTPUT);
  digitalWrite(PIN_BL, HIGH);
  tft.init();
  tft.setRotation(1);  // landscape 320x240
  // Kalibrasi touch XPT2046 bawaan modul 2.8" (sesuaikan bila meleset)
  uint16_t calData[5] = {275, 3620, 264, 3532, 1};
  tft.setTouch(calData);
  Wire.begin(8, 9);    // touch CST816 (kalau ada)
  configTime(7 * 3600, 0, "pool.ntp.org");  // WIB
  if (LittleFS.begin(true) && LittleFS.exists("/layout.json")) {
    File f = LittleFS.open("/layout.json", "r");
    layoutJson = f.readString();
    f.close();
  }
  if (layoutJson.isEmpty()) layoutJson = FPSTR(DEFAULT_LAYOUT);
  renderLayout();
  addLog("LCD aktif, layout PanelForge siap (POST /layout)");
}

static void lcdRoutes() {
  server.on("/layout", HTTP_GET, []() {
    server.send(200, "application/json", layoutJson);
  });
  server.on("/layout", HTTP_POST, []() {
    String body = server.arg("plain");
    JsonDocument doc;
    if (body.isEmpty() || deserializeJson(doc, body)) {
      server.send(400, "text/plain", "JSON tidak valid");
      return;
    }
    String err;
    if (!layoutValid(doc, err)) {
      server.send(400, "text/plain", "layout tidak valid: " + err);
      return;
    }
    layoutJson = body;
    layoutScreenIdx = 0;
    if (LittleFS.begin(true)) {
      File f = LittleFS.open("/layout.json", "w");
      f.print(layoutJson);
      f.close();
    }
    renderLayout();
    addLog("layout baru diterima dari editor (" + String(body.length()) + " byte)");
    server.send(200, "text/plain", "OK");
  });
}

// Tap layar: tombol backlight di layout, selain itu cuma log koordinat
static void handleTouchTap(int lx, int ly);
static void lcdTouchPoll() {
  // XPT2046 dulu (modul ILI9341 2.8" resistif)
  uint16_t txp = 0, typ = 0;
  if (tft.getTouch(&txp, &typ)) {
    handleTouchTap((int)txp, (int)typ);
    return;
  }
  Wire.beginTransmission(0x15);
  Wire.write(0x01);
  if (Wire.endTransmission(false) != 0) return;  // tidak ada touch
  if (Wire.requestFrom(0x15, 6) != 6) return;
  uint8_t b[6];
  for (int i = 0; i < 6; i++) b[i] = Wire.read();
  if (b[1] == 0) return;  // tidak ada jari
  int tx = ((b[2] & 0x0F) << 8) | b[3];
  int ty = ((b[4] & 0x0F) << 8) | b[5];
  // panel portrait mentah -> landscape
  int lx = ty, ly = 239 - tx;
  if (lx < 0) lx = 0;
  if (lx > 319) lx = 319;
  if (ly < 0) ly = 0;
  if (ly > 239) ly = 239;
  handleTouchTap(lx, ly);
}

static bool layoutGpioPinOk(int pin) {
  if (!gpioAllowed(pin)) return false;
  // pin LCD/touch + input SPD tidak boleh digerakkan dari layout
  switch (pin) {
    case 10: case 11: case 12: case 13: case 14: case 15:
    case 17: case 18: case 21: case 48:
      return false;
  }
  return true;
}

static void handleTouchTap(int lx, int ly) {
  addLog("touch " + String(lx) + "," + String(ly));
  JsonDocument doc;
  if (deserializeJson(doc, layoutJson)) return;
  for (JsonObject w : layoutCurrentWidgets(doc)) {
    if (String(w["type"] | "") != "button") continue;
    int x = w["x"] | 0, y = w["y"] | 0, ww = w["w"] | 0, hh = w["h"] | 0;
    if (!(lx >= x && lx < x + ww && ly >= y && ly < y + hh)) continue;
    JsonObject a = w["action"].as<JsonObject>();
    String act = a["action"] | "";
    if (act.isEmpty() && a["backlight"].is<bool>() && a["backlight"].as<bool>())
      act = "backlight.toggle";  // format legacy v1
    if (act == "backlight.toggle") {
      blOn = !blOn;
      digitalWrite(PIN_BL, blOn ? HIGH : LOW);
      addLog(String("backlight ") + (blOn ? "nyala" : "mati"));
    } else if (act == "screen.next" || act == "screen.prev") {
      int n = layoutScreenCount(doc);
      layoutScreenIdx = (layoutScreenIdx + (act == "screen.next" ? 1 : n - 1)) % n;
      addLog("screen -> " + String(layoutScreenIdx));
      renderLayout();
    } else if (act == "screen.goto") {
      String target = a["target"] | "";
      JsonArray screens = doc["screens"].as<JsonArray>();
      bool found = false;
      for (size_t i = 0; i < screens.size(); i++) {
        if (String(screens[i]["id"] | "") == target) {
          layoutScreenIdx = (int)i; found = true; break;
        }
      }
      addLog(found ? "screen goto " + target : "screen goto tidak ketemu: " + target);
      if (found) renderLayout();
    } else if (act == "gpio.toggle" || act == "gpio.set") {
      int pin = a["pin"] | -1;
      if (!layoutGpioPinOk(pin)) {
        addLog("gpio action ditolak pin " + String(pin));
      } else {
        pinMode(pin, OUTPUT);
        int v = (act == "gpio.toggle") ? (digitalRead(pin) ? 0 : 1)
                                        : ((a["value"] | 0) ? 1 : 0);
        digitalWrite(pin, v ? HIGH : LOW);
        addLog("gpio " + String(pin) + " -> " + String(v));
      }
    } else if (act == "mqtt.publish") {
      String topic = a["topic"] | "espscope/button";
      String payload = a["payload"] | "tap";
      if (payload.length() > 120) payload = payload.substring(0, 120);
      addLog(mqttPublishTo(topic, payload));
    } else if (!act.isEmpty()) {
      addLog("action tidak dikenal, diabaikan: " + act);
    }
    delay(300);  // debounce tap
    return;
  }
}
#endif  // WITH_LCD



// ================= Sensor langsung + MQTT =================
// Serial: SENSOR DHT22|DHT11|DS18B20 <pin> | SENSOR BME280 | SENSOR READ
//         MQTT <broker> <port> <topic> | MQTTPUB | MQTTPREVIEW
// HTTP:   /api/sensor?type=dht22&pin=4 | /api/mqtt (preview payload)
static String sensorType = "";
static int sensorPin = -1;
static uint32_t sensorAt = 0;
static DHT* dht = nullptr;
static OneWire* oneWire = nullptr;
static DallasTemperature* dallas = nullptr;
static Adafruit_BME280 bme;
static bool bmeOk = false;
static String mqttBroker = "", mqttTopic = "espscope/telemetry";
static int mqttPort = 1883;
static WiFiClient mqttNet;
static PubSubClient mqtt(mqttNet);

static String sensorJson() {
  String j = "{\"type\":\"" + sensorType + "\",\"pin\":" + String(sensorPin);
  j += ",\"temp_c\":" + (isnan(sensorTemp) ? String("null") : String(sensorTemp, 1));
  j += ",\"humidity\":" + (isnan(sensorHum) ? String("null") : String(sensorHum, 1));
  j += ",\"pressure_hpa\":" + (isnan(sensorPress) ? String("null") : String(sensorPress, 1));
  j += ",\"age_s\":" + String(sensorAt ? (millis() - sensorAt) / 1000 : -1) + "}";
  return j;
}
static bool sensorSetup(const String& type, int pin) {
  sensorType = type; sensorPin = pin;
  sensorTemp = sensorHum = sensorPress = NAN;
  if (type == "DHT22" || type == "DHT11") {
    if (dht) delete dht;
    dht = new DHT(pin, type == "DHT22" ? DHT22 : DHT11);
    dht->begin();
    return true;
  }
  if (type == "DS18B20") {
    if (dallas) delete dallas;
    if (oneWire) delete oneWire;
    oneWire = new OneWire(pin);
    dallas = new DallasTemperature(oneWire);
    dallas->begin();
    return true;
  }
  if (type == "BME280") {
    Wire.begin(8, 9);
    bmeOk = bme.begin(0x76) || bme.begin(0x77);
    return bmeOk;
  }
  return false;
}
static String sensorRead() {
  if (sensorType == "DHT22" || sensorType == "DHT11") {
    if (!dht) return "ERR sensor belum diset";
    float h = dht->readHumidity(), t = dht->readTemperature();
    if (!isnan(t)) sensorTemp = t;
    if (!isnan(h)) sensorHum = h;
  } else if (sensorType == "DS18B20") {
    if (!dallas) return "ERR sensor belum diset";
    dallas->requestTemperatures();
    float t = dallas->getTempCByIndex(0);
    if (t > -100) sensorTemp = t;
  } else if (sensorType == "BME280") {
    if (!bmeOk) return "ERR BME280 tidak terdeteksi di I2C 0x76/0x77";
    sensorTemp = bme.readTemperature();
    sensorHum = bme.readHumidity();
    sensorPress = bme.readPressure() / 100.0f;
  } else return "ERR sensor belum diset (SENSOR DHT22 <pin>)";
  sensorAt = millis();
  return "SENSOR " + sensorJson();
}
static String mqttPayload() {
  String j = "{\"panel\":\"" + cfgName + "\",\"status\":\"" + state + "\"";
  j += ",\"no_closed\":" + String(noClosed ? "true" : "false");
  j += ",\"nc_closed\":" + String(ncClosed ? "true" : "false");
  j += ",\"sensor\":" + sensorJson();
  j += ",\"ip\":\"" + (WiFi.status() == WL_CONNECTED ? WiFi.localIP().toString() : WiFi.softAPIP().toString()) + "\"";
  j += ",\"rssi\":" + String(WiFi.status() == WL_CONNECTED ? WiFi.RSSI() : 0);
  j += ",\"uptime_s\":" + String((millis() - bootMs) / 1000) + "}";
  return j;
}
static String mqttPublish() {
  if (mqttBroker.isEmpty()) return "ERR broker belum diset (MQTT <broker> <port> <topic>)";
  if (WiFi.status() != WL_CONNECTED) return "ERR WiFi belum konek";
  mqtt.setServer(mqttBroker.c_str(), mqttPort);
  String cid = "espscope-" + WiFi.macAddress();
  cid.replace(":", "");
  if (!mqtt.connected() && !mqtt.connect(cid.c_str()))
    return "ERR MQTT connect gagal rc=" + String(mqtt.state());
  String payload = mqttPayload();
  bool ok = mqtt.publish(mqttTopic.c_str(), payload.c_str());
  mqtt.loop();
  return String(ok ? "OK MQTTPUB " : "ERR MQTTPUB gagal ") + mqttTopic + " " + payload;
}

static String mqttPublishTo(const String& topic, const String& payload) {
  if (mqttBroker.isEmpty()) return "ERR broker belum diset (MQTT <broker> <port> <topic>)";
  if (WiFi.status() != WL_CONNECTED) return "ERR WiFi belum konek";
  mqtt.setServer(mqttBroker.c_str(), mqttPort);
  String cid = "espscope-" + WiFi.macAddress();
  cid.replace(":", "");
  if (!mqtt.connected() && !mqtt.connect(cid.c_str()))
    return "ERR MQTT connect gagal rc=" + String(mqtt.state());
  String body = payload.isEmpty() ? mqttPayload() : payload;
  bool ok = mqtt.publish(topic.c_str(), body.c_str());
  mqtt.loop();
  return String(ok ? "OK MQTTPUB " : "ERR MQTTPUB gagal ") + topic + " " + body;
}

// ================= Kontrol GPIO langsung =================
// Serial: PINMODE <gpio> IN|OUT|PULLUP | WRITE <gpio> 0|1 | READ <gpio>
//         PWM <gpio> <duty 0-255> [freq] | ADC <gpio>
// HTTP:   /api/gpio?pin=4&mode=out&value=1 | ?pin=4&mode=in | ?pin=4&pwm=128
static bool gpioAllowed(int pin) {
  if (pin < 1 || pin > 48) return false;
  if (pin == 19 || pin == 20) return false;          // USB native
  if (pin == 43 || pin == 44) return false;          // UART0
  if (pin >= 26 && pin <= 32) return false;          // flash/PSRAM
  return true;
}
static String gpioCmd(const String& cmd, int pin, const String& arg, int val) {
  if (!gpioAllowed(pin)) return "ERR pin " + String(pin) + " cadangan/tidak aman";
  if (cmd == "PINMODE") {
    if (arg == "OUT") pinMode(pin, OUTPUT);
    else if (arg == "PULLUP") pinMode(pin, INPUT_PULLUP);
    else pinMode(pin, INPUT);
    return "OK PINMODE " + String(pin) + " " + arg;
  }
  if (cmd == "WRITE") {
    pinMode(pin, OUTPUT);
    digitalWrite(pin, val ? HIGH : LOW);
    return "OK WRITE " + String(pin) + " " + String(val ? 1 : 0);
  }
  if (cmd == "READ") return "READ " + String(pin) + " " + String(digitalRead(pin));
  if (cmd == "ADC") return "ADC " + String(pin) + " " + String(analogRead(pin)) +
                            " " + String(analogReadMilliVolts(pin)) + "mV";
  if (cmd == "PWM") {
    int duty = constrain(val, 0, 255);
    ledcAttach(pin, 5000, 8);
    ledcWrite(pin, duty);
    return "OK PWM " + String(pin) + " " + String(duty);
  }
  return "ERR perintah GPIO tidak dikenal";
}

// ================= Provisioning via USB serial =================
// Protokol baris (115200): PING | SCAN | WIFI<tab>ssid<tab>password | STATUS
// Dipakai GUI desktop: deteksi board -> scan WiFi -> kirim SSID/password.
static void serialProvisionPoll() {
  static String line;
  while (Serial.available()) {
    char c = (char)Serial.read();
    if (c == '\n' || c == '\r') {
      line.trim();
      if (line.isEmpty()) continue;
      if (line == "PING") {
        Serial.printf("PONG {\"chip\":\"ESP32-S3\",\"flash_mb\":%u,\"psram\":%s,"
                      "\"mac\":\"%s\",\"status\":\"%s\"}\n",
                      (unsigned)(ESP.getFlashChipSize() / 1048576),
                      psramFound() ? "true" : "false",
                      WiFi.macAddress().c_str(), state.c_str());
      } else if (line == "SCAN") {
        int n = WiFi.scanNetworks();
        Serial.printf("SCAN_BEGIN %d\n", n);
        for (int i = 0; i < n; i++)
          Serial.printf("AP\t%s\t%d\t%d\n", WiFi.SSID(i).c_str(),
                        WiFi.RSSI(i), (int)WiFi.encryptionType(i));
        Serial.println("SCAN_END");
        WiFi.scanDelete();
      } else if (line.startsWith("WIFI\t")) {
        int t1 = line.indexOf('\t', 5);
        String ssid = t1 > 0 ? line.substring(5, t1) : line.substring(5);
        String pass = t1 > 0 ? line.substring(t1 + 1) : "";
        prefs.putString("ssid", ssid);
        prefs.putString("pass", pass);
        cfgSsid = ssid;
        cfgPass = pass;
        Serial.println("WIFI_SAVED " + ssid);
        WiFi.disconnect();
        WiFi.begin(cfgSsid.c_str(), cfgPass.c_str());
        uint32_t t0 = millis();
        while (WiFi.status() != WL_CONNECTED && millis() - t0 < 15000) delay(200);
        if (WiFi.status() == WL_CONNECTED)
          Serial.println("WIFI_OK " + WiFi.localIP().toString());
        else
          Serial.println("WIFI_FAIL timeout, cek SSID/password");
      } else if (line.startsWith("PINMODE ") || line.startsWith("WRITE ") ||
                 line.startsWith("READ ") || line.startsWith("PWM ") ||
                 line.startsWith("ADC ")) {
        // format: CMD <gpio> [arg]
        int sp1 = line.indexOf(' ');
        int sp2 = line.indexOf(' ', sp1 + 1);
        String cmd = line.substring(0, sp1);
        int pin = line.substring(sp1 + 1, sp2 > 0 ? sp2 : line.length()).toInt();
        String arg = sp2 > 0 ? line.substring(sp2 + 1) : "";
        Serial.println(gpioCmd(cmd, pin, arg, arg.toInt()));
      } else if (line.startsWith("SENSOR ")) {
        // SENSOR DHT22 4 | SENSOR BME280 | SENSOR READ
        String rest = line.substring(7);
        int sp = rest.indexOf(' ');
        String type = sp > 0 ? rest.substring(0, sp) : rest;
        int pin = sp > 0 ? rest.substring(sp + 1).toInt() : -1;
        if (type == "READ") Serial.println(sensorRead());
        else if (sensorSetup(type, pin)) Serial.println("OK SENSOR " + type + " pin " + String(pin));
        else Serial.println("ERR SENSOR setup gagal: " + type);
      } else if (line.startsWith("MQTT ")) {
        // MQTT <broker> <port> <topic>
        String rest = line.substring(5);
        int s1 = rest.indexOf(' '), s2 = rest.indexOf(' ', s1 + 1);
        mqttBroker = rest.substring(0, s1);
        mqttPort = rest.substring(s1 + 1, s2).toInt();
        mqttTopic = rest.substring(s2 + 1);
        prefs.putString("mqtt_broker", mqttBroker);
        prefs.putInt("mqtt_port", mqttPort);
        prefs.putString("mqtt_topic", mqttTopic);
        Serial.println("OK MQTT " + mqttBroker + ":" + String(mqttPort) + " " + mqttTopic);
      } else if (line == "MQTTPUB") {
        Serial.println(mqttPublish());
      } else if (line == "MQTTPREVIEW") {
        Serial.println("MQTTPREVIEW " + mqttTopic + " " + mqttPayload());
      } else if (line == "STATUS") {
        Serial.println("STATUS " + jsonStatus());
      } else {
        Serial.println("ERR perintah tidak dikenal: " + line);
      }
      line = "";
    } else if (line.length() < 300) {
      line += c;
    }
  }
}

void setup() {
  bootMs = millis();
  Serial.begin(115200);
  pinMode(PIN_NO, INPUT_PULLUP);
  pinMode(PIN_NC, INPUT_PULLUP);

  prefs.begin("spdmon", false);
  cfgSsid = prefs.getString("ssid", "");
  cfgPass = prefs.getString("pass", "");
  cfgName = prefs.getString("name", "Panel SPD");
  cfgWebhook = prefs.getString("hook", "");
  mqttBroker = prefs.getString("mqtt_broker", "");
  mqttPort = prefs.getInt("mqtt_port", 1883);
  mqttTopic = prefs.getString("mqtt_topic", "espscope/telemetry");

  WiFi.mode(WIFI_AP_STA);
  WiFi.softAP(AP_SSID);
  if (!cfgSsid.isEmpty()) WiFi.begin(cfgSsid.c_str(), cfgPass.c_str());
  addLog("AP " + String(AP_SSID) + " di " + WiFi.softAPIP().toString());

  server.on("/", []() { server.send_P(200, "text/html", PAGE); });
  server.on("/api/status", []() { server.send(200, "application/json", jsonStatus()); });
  server.on("/api/log", []() { server.send(200, "text/plain", logBuf); });
  server.on("/api/gpio", []() {
    int pin = server.arg("pin").toInt();
    String out;
    if (server.hasArg("pwm")) out = gpioCmd("PWM", pin, "", server.arg("pwm").toInt());
    else if (server.hasArg("value")) out = gpioCmd("WRITE", pin, "", server.arg("value").toInt());
    else if (server.arg("mode") == "out") out = gpioCmd("PINMODE", pin, "OUT", 0);
    else if (server.arg("mode") == "pullup") out = gpioCmd("PINMODE", pin, "PULLUP", 0);
    else if (server.hasArg("adc")) out = gpioCmd("ADC", pin, "", 0);
    else { gpioCmd("PINMODE", pin, "IN", 0); out = gpioCmd("READ", pin, "", 0); }
    server.send(200, "text/plain", out);
  });
  server.on("/api/sensor", []() {
    if (server.hasArg("type")) {
      String t = server.arg("type"); t.toUpperCase();
      sensorSetup(t, server.arg("pin").toInt());
    }
    server.send(200, "application/json", sensorRead().substring(7));
  });
  server.on("/api/mqtt", []() {
    if (server.hasArg("broker")) {
      mqttBroker = server.arg("broker");
      mqttPort = server.arg("port").toInt();
      if (server.hasArg("topic")) mqttTopic = server.arg("topic");
    }
    if (server.hasArg("publish")) { server.send(200, "text/plain", mqttPublish()); return; }
    server.send(200, "application/json",
      "{\"broker\":\"" + mqttBroker + "\",\"port\":" + String(mqttPort) +
      ",\"topic\":\"" + mqttTopic + "\",\"payload\":" + mqttPayload() + "}");
  });
  server.on("/config", []() { server.send(200, "text/html", configPage()); });
  server.on("/save", HTTP_POST, []() {
    prefs.putString("name", server.arg("name"));
    prefs.putString("ssid", server.arg("ssid"));
    if (!server.arg("pass").isEmpty()) prefs.putString("pass", server.arg("pass"));
    prefs.putString("hook", server.arg("hook"));
    server.send(200, "text/html", "Tersimpan, restart... <a href=/>kembali</a>");
    delay(500);
    ESP.restart();
  });
  updater.setup(&server, "/update");
#ifdef WITH_LCD
  lcdRoutes();
#endif
  server.begin();
#ifdef WITH_LCD
  lcdSetup();
#endif
  addLog("web server jalan");
}

void loop() {
  server.handleClient();
  serialProvisionPoll();
#ifdef WITH_LCD
  static uint32_t lastLcd = 0;
  if (millis() - lastLcd > 2000) { lastLcd = millis(); renderLayout(); }
  lcdTouchPoll();
#endif
  static uint32_t last = 0;
  if (millis() - last < 200) return;
  last = millis();

  // debounce sederhana: baca 5x
  int noLow = 0, ncLow = 0;
  for (int i = 0; i < 5; i++) {
    if (digitalRead(PIN_NO) == LOW) noLow++;
    if (digitalRead(PIN_NC) == LOW) ncLow++;
    delay(2);
  }
  noClosed = noLow >= 3;
  ncClosed = ncLow >= 3;
  state = computeState();

  if (state != prevState) {
    addLog("status: " + prevState + " -> " + state +
           " (NO=" + (noClosed ? "tutup" : "buka") +
           ", NC=" + (ncClosed ? "tutup" : "buka") + ")");
    if (!prevState.isEmpty()) sendWebhook(state);
#ifdef WITH_LCD
    renderLayout();
#endif
    prevState = state;
    stateSince = millis();
  }
}
