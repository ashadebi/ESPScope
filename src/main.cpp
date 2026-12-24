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
#include <WiFiClientSecure.h>
#include <HTTPUpdateServer.h>
#include <DHT.h>
#include <OneWire.h>
#include <DallasTemperature.h>
#include <Wire.h>
#include <Adafruit_BME280.h>
#include <PubSubClient.h>
#include <ESPmDNS.h>
#include <time.h>

static const int PIN_NO = 18;
static const int PIN_NC = 17;  // GPIO19/20 dipakai USB native S3
static const char* AP_SSID = "SPD-Monitor";

// mDNS: board bisa dijangkau sebagai espscope.local (GUI auto-detect IP)
static bool mdnsStarted = false;
static String mdnsIp, mdnsName;  // nama ikut dicek: ganti nama -> TXT refresh
static void startMdns(const String& panelName, const String& st) {
  String ip = WiFi.status() == WL_CONNECTED ? WiFi.localIP().toString()
                                            : WiFi.softAPIP().toString();
  if (mdnsStarted && ip == mdnsIp && panelName == mdnsName) return;
  if (mdnsStarted) MDNS.end();
  if (MDNS.begin("espscope")) {
    MDNS.addService("http", "tcp", 80);
    MDNS.addServiceTxt("http", "tcp", "panel", panelName.c_str());
    MDNS.addServiceTxt("http", "tcp", "status", st.c_str());
    MDNS.addServiceTxt("http", "tcp", "app", "ESPScope");
    mdnsStarted = true;
    mdnsIp = ip;
    mdnsName = panelName;
  }
}

WebServer server(80);
HTTPUpdateServer updater;
Preferences prefs;

String cfgSsid, cfgPass, cfgName, cfgWebhook;
String cfgTgToken, cfgTgChat;  // Telegram bot (token jangan pernah di-log)
String tgTplStatus, tgTplTest, tgTplGpio, tgTplSensor;
int tgGpioPin = -1;              // pin dipantau untuk alert GPIO (-1=mati)
static bool gpioAllowedFwd(int pin);
String tgSensorBind = "temp";    // temp|hum|press
String tgSensorOp = ">";
float tgSensorVal = 30.0f;
static float sensorTemp = NAN, sensorHum = NAN, sensorPress = NAN;
static String sensorType = "";
static int sensorPin = -1;
static uint32_t sensorAt = 0;
static String mqttBroker = "", mqttTopic = "espscope/telemetry";
static int mqttPort = 1883;
static uint32_t mqttLastMs = 0;
static bool mqttLastOk = false;
static String mqttLastTopic = "";
static bool gpioAllowed(int pin);
String state = "BOOT", prevState = "";
// State GPIO terakhir yang diset (switch widget di layout/display):
// /api/status menyertakannya sebagai "gpio":{"4":1,...}
static int gpioTrackPin[16];
static int gpioTrackVal[16];
static int gpioTrackN = 0;
static void trackGpio(int pin, int v) {
  for (int i = 0; i < gpioTrackN; i++)
    if (gpioTrackPin[i] == pin) { gpioTrackVal[i] = v ? 1 : 0; return; }
  if (gpioTrackN < 16) {
    gpioTrackPin[gpioTrackN] = pin;
    gpioTrackVal[gpioTrackN] = v ? 1 : 0;
    gpioTrackN++;
  }
}
int gpioTrackedVal(int pin) {
  for (int i = 0; i < gpioTrackN; i++)
    if (gpioTrackPin[i] == pin) return gpioTrackVal[i];
  return -1;
}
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

static uint32_t uptimeSec() { return (millis() - bootMs) / 1000; }
static bool wifiUp() { return WiFi.status() == WL_CONNECTED; }
static String ipStr() { return wifiUp() ? WiFi.localIP().toString() : WiFi.softAPIP().toString(); }
static String ssidStr() { return wifiUp() ? WiFi.SSID() : String(AP_SSID); }
static float heapPct() { return 100.0f * ESP.getFreeHeap() / ESP.getHeapSize(); }
static int sensorAgeS() { return sensorAt ? (int)((millis() - sensorAt) / 1000) : -1; }
static int mqttLastAgeS() { return mqttLastMs ? (int)((millis() - mqttLastMs) / 1000) : -1; }
static String mqttLastStr() {
  if (!mqttLastMs) return "--";
  return String(mqttLastOk ? "OK " : "GAGAL ") + mqttLastAgeS() + " dtk lalu";
}
static const char* DAY_ID[7] = {"Minggu","Senin","Selasa","Rabu","Kamis","Jumat","Sabtu"};
static bool localTm(struct tm& t) {
  return getLocalTime(&t, 10) && t.tm_year > 120;  // NTP belum sinkron = tahun 1970
}
static String timeBind(const String& bind) {
  struct tm t;
  if (!localTm(t)) return bind == "time.day" ? String("--") : String("--:--");
  char b[40];
  if (bind == "time.hhmm") strftime(b, sizeof(b), "%H:%M", &t);
  else if (bind == "time.hhmmss") strftime(b, sizeof(b), "%H:%M:%S", &t);
  else if (bind == "time.date") strftime(b, sizeof(b), "%d-%m-%Y", &t);
  else if (bind == "time.day") return String(DAY_ID[t.tm_wday]);
  else {  // time.datetime
    char d[24]; strftime(d, sizeof(d), "%d-%m-%Y %H:%M", &t);
    return String(DAY_ID[t.tm_wday]) + " " + d;
  }
  return String(b);
}
// Nilai GPIO untuk bind gpio.N: state terlacak dulu, lalu baca pin aman
static int gpioBindVal(int pin) {
  if (!gpioAllowed(pin)) return -1;
  int v = gpioTrackedVal(pin);
  return v >= 0 ? v : digitalRead(pin);
}

static void addLog(const String& m) {
  logBuf = "[" + uptimeStr() + "] " + m + "\n" + logBuf;
  if (logBuf.length() > 4000) logBuf = logBuf.substring(0, 4000);
  Serial.println(m);
}

// Nama board (pref NVS "name", default "Panel SPD"): identitas board di
// alert Telegram ({panel}), /api/status, mDNS TXT, dashboard, MQTT/webhook.
static bool setBoardName(String name, String* err = nullptr) {
  name.trim();
  if (name.isEmpty()) { if (err) *err = "nama board tidak boleh kosong"; return false; }
  if (name.length() > 32) { if (err) *err = "nama board maks 32 karakter"; return false; }
  cfgName = name;
  prefs.putString("name", cfgName);
  addLog("nama board: " + cfgName);
  return true;
}
static String htmlEscape(const String& in) {
  String out;
  for (size_t i = 0; i < in.length(); i++) {
    char c = in[i];
    if (c == '&') out += "&amp;";
    else if (c == '<') out += "&lt;";
    else if (c == '>') out += "&gt;";
    else if (c == '\'') out += "&#39;";
    else if (c == '"') out += "&quot;";
    else out += c;
  }
  return out;
}

static String computeState() {
  if (!noClosed && ncClosed) return "SEHAT";
  if (noClosed && !ncClosed) return "RUSAK";
  if (!noClosed && !ncClosed) return "PUTUS";
  return "ERROR_WIRING";
}

static String jsonEscape(const String& in);
static void sendWebhook(const String& st) {
  if (cfgWebhook.isEmpty() || WiFi.status() != WL_CONNECTED) return;
  HTTPClient http;
  http.begin(cfgWebhook);
  http.addHeader("Content-Type", "application/json");
  String body = "{\"panel\":\"" + jsonEscape(cfgName) + "\",\"board_name\":\"" + jsonEscape(cfgName) + "\",\"status\":\"" + st +
                "\",\"no_closed\":" + (noClosed ? "true" : "false") +
                ",\"nc_closed\":" + (ncClosed ? "true" : "false") + "}";
  int code = http.POST(body);
  addLog("webhook -> " + String(code));
  http.end();
}


// ================= Telegram bot alert =================
// Config NVS: tg_token, tg_chat. Token tidak pernah ditulis ke log/serial.
// HTTPS ke api.telegram.org; setInsecure = tanpa verifikasi sertifikat CA
// (praktis untuk ESP32 tanpa bundle CA; risiko MITM di LAN diterima untuk
// alert, token tetap terenkripsi TLS di perjalanan).
static String jsonEscape(const String& in) {
  String out;
  for (size_t i = 0; i < in.length(); i++) {
    char c = in[i];
    if (c == '"') out += "\\\"";
    else if (c == '\\') out += "\\\\";
    else if (c == '\n') out += "\\n";
    else if (c == '\r') out += "\\r";
    else if (c == '\t') out += "\\t";
    else if ((uint8_t)c < 0x20) { char b[8]; snprintf(b, sizeof(b), "\\u%04x", c); out += b; }
    else out += c;
  }
  return out;
}
static bool telegramConfigured() { return !cfgTgToken.isEmpty() && !cfgTgChat.isEmpty(); }
static String tgChatMasked() {
  if (cfgTgChat.length() <= 3) return cfgTgChat.isEmpty() ? String("") : String("***");
  return "***" + cfgTgChat.substring(cfgTgChat.length() - 3);
}
static bool telegramSend(const String& text, String* err = nullptr) {
  if (!telegramConfigured()) { if (err) *err = "token/chat belum diset"; return false; }
  if (WiFi.status() != WL_CONNECTED) { if (err) *err = "WiFi belum konek"; return false; }
  WiFiClientSecure client;
  client.setInsecure();  // lihat catatan di atas
  client.setTimeout(10);
  HTTPClient http;
  String url = "https://api.telegram.org/bot" + cfgTgToken + "/sendMessage";
  if (!http.begin(client, url)) { if (err) *err = "begin gagal"; return false; }
  http.addHeader("Content-Type", "application/json");
  String body = "{\"chat_id\":\"" + jsonEscape(cfgTgChat) +
                "\",\"text\":\"" + jsonEscape(text) + "\"}";
  int code = http.POST(body);
  String resp = code > 0 ? http.getString() : "";
  http.end();
  if (code == 200) { addLog("telegram terkirim"); return true; }
  if (err) *err = "HTTP " + String(code) + (resp.isEmpty() ? "" : " " + resp.substring(0, 120));
  addLog("telegram gagal HTTP " + String(code));
  return false;
}

static String tgDefaultTpl(const String& kind) {
  if (kind == "test") return "🔔 {panel}\npesan test dari ESP32\nStatus: {status}\nIP: {ip}\nUptime: {uptime}";
  if (kind == "gpio") return "💡 Lampu {nilai} (GPIO{pin}) — {panel}";
  if (kind == "sensor") return "🌡 {panel}: sensor {nilai} melewati ambang {ambang}";
  return "{panel}\nStatus: {status_lama} -> {status}\nIP: {ip}\nUptime: {uptime}";
}
static String tgRender(String tpl, const String& oldSt = "", int pin = -1,
                       const String& nilai = "", const String& ambang = "") {
  auto rep = [&](const char* k, const String& v) { tpl.replace(k, v); };
  rep("{panel}", cfgName);
  rep("{status_lama}", oldSt);
  rep("{status}", state);
  rep("{ip}", WiFi.status() == WL_CONNECTED ? WiFi.localIP().toString() : WiFi.softAPIP().toString());
  rep("{rssi}", String(WiFi.status() == WL_CONNECTED ? WiFi.RSSI() : 0));
  rep("{uptime}", uptimeStr());
  rep("{sensor.temp}", isnan(sensorTemp) ? String("--") : String(sensorTemp, 1));
  rep("{sensor.hum}", isnan(sensorHum) ? String("--") : String(sensorHum, 0));
  rep("{sensor.press}", isnan(sensorPress) ? String("--") : String(sensorPress, 0));
  rep("{no}", noClosed ? "TERTUTUP" : "terbuka");
  rep("{nc}", ncClosed ? "TERTUTUP" : "terbuka");
  rep("{heap}", String(ESP.getFreeHeap()));
  rep("{pin}", String(pin));
  rep("{nilai}", nilai);
  rep("{ambang}", ambang);
  // placeholder tak dikenal dibiarkan apa adanya
  return tpl;
}
static String tgTplOr(const String& tpl, const String& kind) {
  return tpl.isEmpty() ? tgDefaultTpl(kind) : tpl;
}
static String telegramTestText() {
  return tgRender(tgTplOr(tgTplTest, "test"));
}
static void telegramAlertStatus(const String& oldSt, const String& newSt) {
  if (!telegramConfigured()) return;
  String icon = newSt == "SEHAT" ? "✅" : (newSt == "RUSAK" ? "🚨" : "⚠️");
  telegramSend(icon + " " + tgRender(tgTplOr(tgTplStatus, "status"), oldSt));
}



static void tgSaveAll() {
  prefs.putString("tg_token", cfgTgToken);
  prefs.putString("tg_chat", cfgTgChat);
  prefs.putString("tg_tpl_status", tgTplStatus);
  prefs.putString("tg_tpl_test", tgTplTest);
  prefs.putString("tg_tpl_gpio", tgTplGpio);
  prefs.putString("tg_tpl_sensor", tgTplSensor);
  prefs.putInt("tg_gpio_pin", tgGpioPin);
  prefs.putString("tg_sensor_bind", tgSensorBind);
  prefs.putString("tg_sensor_op", tgSensorOp);
  prefs.putFloat("tg_sensor_val", tgSensorVal);
}
static String tgUnescapeTpl(String t) { t.replace("\\n", "\n"); return t; }

// Event alert tambahan: GPIO berubah + sensor melewati ambang
static void telegramEventsPoll() {
  if (!telegramConfigured()) return;
  static int lastGpio = -1;
  static uint32_t gpioSince = 0;
  if (tgGpioPin >= 0 && gpioAllowedFwd(tgGpioPin)) {
    int v = digitalRead(tgGpioPin);
    if (lastGpio < 0) { lastGpio = v; gpioSince = millis(); }
    else if (v != lastGpio && millis() - gpioSince > 300) {  // debounce 300ms stabil
      lastGpio = v; gpioSince = millis();
      telegramSend(tgRender(tgTplOr(tgTplGpio, "gpio"), "", tgGpioPin,
                            v ? "ON (HIGH)" : "OFF (LOW)"));
    }
  }
  float cur = NAN;
  if (tgSensorBind == "temp") cur = sensorTemp;
  else if (tgSensorBind == "hum") cur = sensorHum;
  else if (tgSensorBind == "press") cur = sensorPress;
  if (!isnan(cur)) {
    static bool over = false;
    static uint32_t lastSent = 0;
    bool hit = (tgSensorOp == "<") ? (cur < tgSensorVal) : (cur > tgSensorVal);
    // hysteresis: reset hanya setelah kembali melewati ambang +-5%
    float hyst = fabsf(tgSensorVal) * 0.05f + 0.1f;
    bool cleared = (tgSensorOp == "<") ? (cur > tgSensorVal + hyst)
                                       : (cur < tgSensorVal - hyst);
    if (hit && !over && millis() - lastSent > 300000UL) {  // cooldown 5 menit
      over = true; lastSent = millis();
      telegramSend(tgRender(tgTplOr(tgTplSensor, "sensor"), "", -1,
                            String(cur, 1), String(tgSensorVal, 1)));
    } else if (cleared) {
      over = false;
    }
  }
}


// ================= Data eksternal tren (cuaca/udara/crypto) =================
// Open-Meteo (gratis, tanpa key) + Binance public ticker. Fetch HTTPS
// setInsecure berkala hanya saat WiFi STA konek; gagal = cache lama tetap.
// Cuaca+udara 15 menit, crypto 5 menit. Satu fetch per putaran loop agar
// tidak memblokir lama. Lokasi NVS: wx_lat/wx_lon/wx_city.
static float wxLat = -7.2575f, wxLon = 112.7521f;
static String wxCity = "Surabaya";
static float wxTemp = NAN, wxHum = NAN, wxWind = NAN;
static int wxCode = -1;
static float wxTodayMax = NAN, wxTodayMin = NAN;
static float wxTomMax = NAN, wxTomMin = NAN;
static int wxTomCode = -1;
static float airPm25 = NAN, airPm10 = NAN, airAqi = NAN;
static float cryptoBtc = NAN, cryptoEth = NAN;
static uint32_t wxAt = 0, airAt = 0, cryptoAt = 0;
static uint32_t wxNextMs = 0, cryptoNextMs = 0;
static String cryptoErr = "belum fetch";
static int cryptoHttp = 0;
static int extQueue = 0;  // bitmask: 1 cuaca, 2 udara, 4 btc, 8 eth

static String wxCond(int code) {
  switch (code) {
    case 0: return "Cerah";
    case 1: return "Cerah berawan";
    case 2: return "Berawan sebagian";
    case 3: return "Mendung";
    case 45: case 48: return "Kabut";
    case 51: case 53: case 55: return "Gerimis";
    case 56: case 57: return "Gerimis beku";
    case 61: return "Hujan ringan";
    case 63: return "Hujan";
    case 65: return "Hujan lebat";
    case 66: case 67: return "Hujan beku";
    case 71: case 73: case 75: case 77: return "Salju";
    case 80: return "Hujan lokal ringan";
    case 81: return "Hujan lokal";
    case 82: return "Hujan lokal lebat";
    case 85: case 86: return "Hujan salju";
    case 95: return "Petir";
    case 96: case 99: return "Petir + es";
    default: return "--";
  }
}
static String moneyStr(float v) {
  if (isnan(v)) return "--";
  long n = lroundf(v);
  String digits = String(n), out = "$";
  int len = digits.length();
  for (int i = 0; i < len; i++) {
    if (i && (len - i) % 3 == 0) out += ",";
    out += digits[i];
  }
  return out;
}
// Ambil angka sesudah "key": mulai pencarian dari posisi from; NAN bila tidak ada
static float jsonNumAfter(const String& j, const String& key, int from = 0) {
  String pat = "\"" + key + "\":";
  int i = j.indexOf(pat, from);
  if (i < 0) return NAN;
  i += pat.length();
  while (i < (int)j.length() && (j[i] == ' ' || j[i] == '"')) i++;
  if (j.startsWith("null", i)) return NAN;
  return j.substring(i, i + 24).toFloat();
}
// Ambil elemen ke-idx dari array "key":[a,b,...]
static float jsonArrNum(const String& j, const String& key, int idx) {
  String pat = "\"" + key + "\":[";
  int i = j.indexOf(pat);
  if (i < 0) return NAN;
  i += pat.length();
  for (int k = 0; k < idx; k++) {
    i = j.indexOf(',', i);
    if (i < 0) return NAN;
    i++;
  }
  while (i < (int)j.length() && j[i] == ' ') i++;
  if (j.startsWith("null", i)) return NAN;
  return j.substring(i, i + 24).toFloat();
}
static String httpsGet(const String& url, int* codeOut = nullptr) {
  WiFiClientSecure client;
  client.setInsecure();
  client.setTimeout(8);
  HTTPClient http;
  http.setTimeout(8000);
  if (!http.begin(client, url)) { if (codeOut) *codeOut = -1000; return ""; }
  http.addHeader("User-Agent", "ESPScope-ESP32");
  http.addHeader("Accept", "application/json");
  int code = http.GET();
  if (codeOut) *codeOut = code;
  String body = code == 200 ? http.getString() : "";
  http.end();
  if (code != 200) addLog("fetch eksternal gagal HTTP " + String(code));
  return body;
}
static String wxCoord(float v) { return String(v, 4); }
static void fetchWeather() {
  String url = "https://api.open-meteo.com/v1/forecast?latitude=" + wxCoord(wxLat) +
    "&longitude=" + wxCoord(wxLon) +
    "&current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m" +
    "&daily=weather_code,temperature_2m_max,temperature_2m_min" +
    "&forecast_days=2&timezone=Asia%2FJakarta";
  String j = httpsGet(url);
  if (j.isEmpty()) return;
  int cur = j.indexOf("\"current\":{");
  if (cur < 0) cur = 0;
  float t = jsonNumAfter(j, "temperature_2m", cur);
  if (!isnan(t)) wxTemp = t;
  float h = jsonNumAfter(j, "relative_humidity_2m", cur);
  if (!isnan(h)) wxHum = h;
  float c = jsonNumAfter(j, "weather_code", cur);
  if (!isnan(c)) wxCode = (int)c;
  float w = jsonNumAfter(j, "wind_speed_10m", cur);
  if (!isnan(w)) wxWind = w;
  int daily = j.indexOf("\"daily\":{");
  if (daily >= 0) {
    String dj = j.substring(daily);
    float v;
    if (!isnan(v = jsonArrNum(dj, "temperature_2m_max", 0))) wxTodayMax = v;
    if (!isnan(v = jsonArrNum(dj, "temperature_2m_min", 0))) wxTodayMin = v;
    if (!isnan(v = jsonArrNum(dj, "temperature_2m_max", 1))) wxTomMax = v;
    if (!isnan(v = jsonArrNum(dj, "temperature_2m_min", 1))) wxTomMin = v;
    if (!isnan(v = jsonArrNum(dj, "weather_code", 1))) wxTomCode = (int)v;
  }
  wxAt = millis();
  addLog("cuaca " + wxCity + " " + String(wxTemp, 1) + "C " + wxCond(wxCode));
}
static void fetchAir() {
  String url = "https://air-quality-api.open-meteo.com/v1/air-quality?latitude=" +
    wxCoord(wxLat) + "&longitude=" + wxCoord(wxLon) +
    "&current=pm2_5,pm10,us_aqi&timezone=Asia%2FJakarta";
  String j = httpsGet(url);
  if (j.isEmpty()) return;
  int cur = j.indexOf("\"current\":{");
  if (cur < 0) cur = 0;
  float v;
  if (!isnan(v = jsonNumAfter(j, "pm2_5", cur))) airPm25 = v;
  if (!isnan(v = jsonNumAfter(j, "pm10", cur))) airPm10 = v;
  if (!isnan(v = jsonNumAfter(j, "us_aqi", cur))) airAqi = v;
  airAt = millis();
}
// Crypto: primer data-api.binance.vision (publik, tanpa geo-block;
// api.binance.com terblokir di sebagian wilayah termasuk Indonesia),
// fallback CoinGecko simple/price. true bila BTC+ETH dua-duanya dapat.
static bool fetchCryptoAll() {
  float btc = NAN, eth = NAN;
  int code = 0;
  String j = httpsGet("https://data-api.binance.vision/api/v3/ticker/price?symbol=BTCUSDT", &code);
  cryptoHttp = code;
  if (!j.isEmpty()) btc = jsonNumAfter(j, "price");
  if (!isnan(btc) && btc > 0) {
    j = httpsGet("https://data-api.binance.vision/api/v3/ticker/price?symbol=ETHUSDT", &code);
    cryptoHttp = code;
    if (!j.isEmpty()) eth = jsonNumAfter(j, "price");
  }
  if (isnan(btc) || btc <= 0 || isnan(eth) || eth <= 0) {
    // Fallback CoinGecko: {"bitcoin":{"usd":N},"ethereum":{"usd":N}}
    int cg = 0;
    j = httpsGet("https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,ethereum&vs_currencies=usd", &cg);
    if (!j.isEmpty()) {
      int bi = j.indexOf("\"bitcoin\"");
      int ei = j.indexOf("\"ethereum\"");
      float b2 = bi >= 0 ? jsonNumAfter(j, "usd", bi) : NAN;
      float e2 = ei >= 0 ? jsonNumAfter(j, "usd", ei) : NAN;
      if (!isnan(b2) && b2 > 0) btc = b2;
      if (!isnan(e2) && e2 > 0) eth = e2;
      if (!isnan(btc) && !isnan(eth)) cryptoHttp = cg;
    } else {
      cryptoErr = "binance.vision HTTP " + String(cryptoHttp) + ", coingecko HTTP " + String(cg);
    }
  }
  bool ok = !isnan(btc) && btc > 0 && !isnan(eth) && eth > 0;
  if (ok) {
    cryptoBtc = btc; cryptoEth = eth; cryptoAt = millis();
    cryptoErr = "";
    Serial.println("CRYPTO_OK btc=" + String(btc, 2) + " eth=" + String(eth, 2) + " http=" + String(cryptoHttp));
    addLog("crypto BTC " + moneyStr(btc) + " ETH " + moneyStr(eth));
  } else {
    if (cryptoErr.isEmpty() || cryptoErr == "belum fetch")
      cryptoErr = "parse gagal / HTTP " + String(cryptoHttp);
    Serial.println("CRYPTO_FAIL http=" + String(cryptoHttp) + " err=" + cryptoErr);
    addLog("crypto gagal: " + cryptoErr);
  }
  return ok;
}
static void extPoll() {
  if (!wifiUp()) return;
  uint32_t now = millis();
  if ((int32_t)(now - wxNextMs) >= 0) {
    extQueue |= 1 | 2;
    wxNextMs = now + 15UL * 60 * 1000;
  }
  if ((int32_t)(now - cryptoNextMs) >= 0) {
    extQueue |= 4;  // cryptoNextMs diatur hasil fetch: sukses 5 mnt, gagal 60 dtk
    cryptoNextMs = now + 60UL * 1000;  // jaga-jaga bila fetch terlewat
  }
  if (!extQueue) return;
  // Crypto didahulukan sampai pertama berhasil (prompt setelah WiFi konek),
  // sesudah itu cuaca/udara jalan seperti biasa.
  if ((extQueue & 4) && cryptoAt == 0) {
    extQueue &= ~4;
    bool ok = fetchCryptoAll();
    cryptoNextMs = millis() + (ok ? 5UL * 60 * 1000 : 60UL * 1000);
  }
  else if (extQueue & 1) { extQueue &= ~1; fetchWeather(); }
  else if (extQueue & 2) { extQueue &= ~2; fetchAir(); }
  else if (extQueue & 4) {
    extQueue &= ~4;
    bool ok = fetchCryptoAll();
    cryptoNextMs = millis() + (ok ? 5UL * 60 * 1000 : 60UL * 1000);
  }
}
static void wxSaveConfig() {
  prefs.putFloat("wx_lat", wxLat);
  prefs.putFloat("wx_lon", wxLon);
  prefs.putString("wx_city", wxCity);
  wxNextMs = 0;  // fetch ulang segera dengan lokasi baru
}
static String numOrNull(float v, int dec = 1) {
  return isnan(v) ? String("null") : String(v, dec);
}
static String weatherJson() {
  String j = "{\"city\":\"" + jsonEscape(wxCity) + "\",\"lat\":" + String(wxLat, 4) +
    ",\"lon\":" + String(wxLon, 4) +
    ",\"temp\":" + numOrNull(wxTemp) + ",\"hum\":" + numOrNull(wxHum, 0) +
    ",\"code\":" + String(wxCode) + ",\"cond\":\"" + wxCond(wxCode) + "\"" +
    ",\"wind\":" + numOrNull(wxWind) +
    ",\"today_max\":" + numOrNull(wxTodayMax) + ",\"today_min\":" + numOrNull(wxTodayMin) +
    ",\"tomorrow_code\":" + String(wxTomCode) +
    ",\"tomorrow_cond\":\"" + wxCond(wxTomCode) + "\"" +
    ",\"tomorrow_max\":" + numOrNull(wxTomMax) +
    ",\"tomorrow_min\":" + numOrNull(wxTomMin) +
    ",\"age_s\":" + String(wxAt ? (int)((millis() - wxAt) / 1000) : -1) + "}";
  return j;
}
static String airJson() {
  return "{\"pm25\":" + numOrNull(airPm25) + ",\"pm10\":" + numOrNull(airPm10) +
    ",\"aqi\":" + numOrNull(airAqi, 0) +
    ",\"age_s\":" + String(airAt ? (int)((millis() - airAt) / 1000) : -1) + "}";
}
static String cryptoJson() {
  return "{\"btc\":" + numOrNull(cryptoBtc, 2) + ",\"eth\":" + numOrNull(cryptoEth, 2) +
    ",\"age_s\":" + String(cryptoAt ? (int)((millis() - cryptoAt) / 1000) : -1) +
    ",\"http\":" + String(cryptoHttp) + ",\"err\":\"" + jsonEscape(cryptoErr) + "\"}";
}

static String jsonStatus() {
  String j = "{";
  j += "\"panel\":\"" + jsonEscape(cfgName) + "\",";
  j += "\"board_name\":\"" + jsonEscape(cfgName) + "\",";
  j += "\"status\":\"" + state + "\",";
  j += "\"no_closed\":" + String(noClosed ? "true" : "false") + ",";
  j += "\"nc_closed\":" + String(ncClosed ? "true" : "false") + ",";
  j += "\"gpio18\":" + String(digitalRead(PIN_NO)) + ",";
  j += "\"gpio17\":" + String(digitalRead(PIN_NC)) + ",";
  j += "\"uptime\":\"" + uptimeStr() + "\",";
  j += "\"uptime_s\":" + String(uptimeSec()) + ",";
  j += "\"wifi\":\"" + jsonEscape(wifiUp() ? WiFi.SSID() : String("(AP saja)")) + "\",";
  j += "\"ssid\":\"" + jsonEscape(ssidStr()) + "\",";
  j += "\"wifi_status\":\"" + String(wifiUp() ? "terhubung" : "AP saja") + "\",";
  j += "\"ip\":\"" + ipStr() + "\",";
  j += "\"rssi\":" + String(wifiUp() ? WiFi.RSSI() : 0) + ",";
  j += "\"chip\":\"" + jsonEscape(String(ESP.getChipModel())) + "\",";
  j += "\"mac\":\"" + WiFi.macAddress() + "\",";
  j += "\"flash_mb\":" + String(ESP.getFlashChipSize() / 1048576) + ",";
  j += "\"psram\":" + String(ESP.getPsramSize() ? "true" : "false") + ",";
  j += "\"psram_mb\":" + String(ESP.getPsramSize() / 1048576) + ",";
  j += "\"free_heap\":" + String(ESP.getFreeHeap()) + ",";
  j += "\"heap_kb\":" + String(ESP.getFreeHeap() / 1024) + ",";
  j += "\"heap_pct\":" + String(heapPct(), 1) + ",";
  j += "\"board_temp\":" + String(temperatureRead(), 1) + ",";
  j += "\"sensor_type\":\"" + jsonEscape(sensorType) + "\",";
  j += "\"sensor_age_s\":" + String(sensorAgeS()) + ",";
  j += "\"sensor_temp\":" + (isnan(sensorTemp) ? String("null") : String(sensorTemp, 1)) + ",";
  j += "\"sensor_hum\":" + (isnan(sensorHum) ? String("null") : String(sensorHum, 1)) + ",";
  j += "\"sensor_press\":" + (isnan(sensorPress) ? String("null") : String(sensorPress, 1)) + ",";
  j += "\"mqtt_broker\":\"" + jsonEscape(mqttBroker) + "\",";
  j += "\"mqtt_topic\":\"" + jsonEscape(mqttTopic) + "\",";
  j += "\"mqtt_last_age_s\":" + String(mqttLastAgeS()) + ",";
  j += "\"mqtt_last_ok\":" + String(mqttLastOk ? "true" : "false") + ",";
  j += "\"mqtt_last_topic\":\"" + jsonEscape(mqttLastTopic) + "\",";
  struct tm t;
  j += "\"datetime\":\"" + (localTm(t) ? jsonEscape(timeBind("time.datetime")) : String("")) + "\",";
  j += "\"weather\":" + weatherJson() + ",";
  j += "\"air\":" + airJson() + ",";
  j += "\"crypto\":" + cryptoJson() + ",";
  j += "\"dsp\":null,";  // board DSP terpisah; binding dsp.* tampil -- di sini
  j += "\"gpio\":{";
  // Pin aman umum selalu dilaporkan (bind gpio.N di Display Mode langsung
  // jalan); nilai terlacak (switch/toggle) menang atas bacaan mentah.
  static const int gpioReport[] = {1,2,4,5,6,7,8,9,16,22,23,24,25,
                                   33,34,35,36,37,38,39,40,41,42,47};
  bool firstGpio = true;
  for (int pin : gpioReport) {
    int v = gpioTrackedVal(pin);
    if (v < 0) v = digitalRead(pin);
    if (!firstGpio) j += ",";
    firstGpio = false;
    j += "\"" + String(pin) + "\":" + String(v);
  }
  for (int i = 0; i < gpioTrackN; i++) {
    bool listed = false;
    for (int pin : gpioReport) if (pin == gpioTrackPin[i]) listed = true;
    if (listed) continue;
    if (!firstGpio) j += ",";
    firstGpio = false;
    j += "\"" + String(gpioTrackPin[i]) + "\":" + String(gpioTrackVal[i]);
  }
  j += "}}";
  return j;
}

static const char PAGE[] PROGMEM = R"HTML(<!doctype html><html lang="id"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>SPD Monitor</title><style>
body{font-family:system-ui,sans-serif;background:#0f172a;color:#e2e8f0;margin:0;padding:20px}
.card{max-width:560px;margin:auto;background:#1e293b;border-radius:16px;padding:24px}
h1{font-size:20px;margin:0 0 4px}.sub{color:#94a3b8;font-size:13px;margin-bottom:20px}
.big{font-size:42px;font-weight:800;text-align:center;padding:28px 0;border-radius:12px;background:#0f172a}
.swrow{display:flex;align-items:center;justify-content:space-between;height:100%;gap:6px}
.swlb{font-weight:800;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.pill{flex:none;width:58px;height:30px;border-radius:15px;background:#64748b;
 position:relative;cursor:pointer;transition:background .2s}
.pill i{position:absolute;top:3px;left:3px;width:24px;height:24px;border-radius:50%;
 background:#fff;transition:left .2s;display:block}
.pill.on{background:#0284c7}.pill.on i{left:31px}
.pill.dis{opacity:.4;cursor:not-allowed}
.sehat{color:#4ade80}.rusak{color:#f87171}.putus{color:#fbbf24}.error{color:#f472b6}
table{width:100%;border-collapse:collapse;margin-top:16px}td{padding:8px 4px;border-bottom:1px solid #334155}
td:last-child{text-align:right;font-weight:600}
a{color:#38bdf8}pre{background:#0f172a;padding:12px;border-radius:8px;overflow:auto;font-size:12px;max-height:180px}
</style></head><body><div class="card">
<h1 id="title">SPD Monitor</h1><div class="sub" id="panel">-</div>
<div class="big" id="status">...</div>
<table>
<tr><td>Kontak NO (GPIO18)</td><td id="no">-</td></tr>
<tr><td>Kontak NC (GPIO17)</td><td id="nc">-</td></tr>
<tr><td>WiFi / IP</td><td id="wifi">-</td></tr>
<tr><td>Uptime</td><td id="up">-</td></tr>
</table>
<p><a href="/display">🖥 Display Mode (TV/HDMI)</a> · <a href="/config">Pengaturan WiFi, webhook &amp; Telegram</a> · <a href="/update">Update firmware (OTA)</a></p>
<pre id="log"></pre></div>
<script>
async function tick(){
 try{
  const s=await (await fetch('/api/status')).json();
  document.getElementById('panel').textContent=s.panel;
  document.getElementById('title').textContent=s.panel||'SPD Monitor';
  document.title=(s.panel||'SPD Monitor')+' — ESPScope';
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

// ================= Display Mode (TV/HDMI lewat browser) =================
// GET /display: panel full-screen untuk TV/monitor HDMI (browser smart TV /
// mini PC / Android box membuka http://<ip>/display). Merender layout yang
// sama dengan LCD (GET /layout, v2 multi-screen / v1), diskalakan dari ruang
// desain 320x240 ke viewport. Tanpa CDN — jalan offline di LAN/AP board.
static const char DISPLAY_PAGE[] PROGMEM = R"HTML(<!doctype html><html lang="id"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>ESPScope Display</title><style>
*{box-sizing:border-box;margin:0;padding:0}
html,body{width:100%;height:100%;background:#000;overflow:hidden;
 font-family:system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:#e2e8f0}
body.hidecur,body.hidecur *{cursor:none!important}
#wrap{position:fixed;inset:0;display:flex;align-items:center;justify-content:center;background:#000}
#stage{position:relative;width:320px;height:240px;flex:none;transform-origin:center center;
 background:#0f172a;border-radius:6px;overflow:hidden}
#stage.light{background:#f1f5f9;color:#0f172a}
body.dim #stage{filter:brightness(.12)}
.w{position:absolute;background:#1e293b;border-radius:6px;padding:5px 8px;overflow:hidden}
#stage.light .w{background:#e2e8f0}
.w .lb{font-size:9px;font-weight:700;letter-spacing:.04em;color:#38bdf8;
 text-transform:uppercase;white-space:nowrap;overflow:hidden}
.w .vl{font-weight:800;line-height:1.15;white-space:nowrap;overflow:hidden}
.w button{width:100%;height:100%;border:0;border-radius:6px;background:#0369a1;color:#fff;
 font:inherit;font-weight:800;cursor:pointer;padding:0 6px}
.w button:active{background:#0284c7}
.w button:disabled{background:#334155;color:#94a3b8;cursor:not-allowed}
.gbar{position:absolute;left:8px;right:8px;bottom:7px;height:11px;border:1px solid #64748b;border-radius:5px}
.swrow{height:100%;display:flex;flex-direction:column;align-items:center;justify-content:space-between}
.swlb{width:100%;font-weight:700;white-space:nowrap;overflow:hidden;line-height:1.15;flex:none;text-align:center}
.pill{position:relative;flex:none;background:#64748b;border-radius:999px;cursor:pointer;transition:background .25s}
.pill i{position:absolute;top:50%;left:8%;width:42%;height:76%;transform:translateY(-50%);
 background:#fff;border-radius:50%;transition:left .25s;display:block}
.pill.on{background:#0284c7}
.pill.on i{left:50%}
.pill.dis{opacity:.45;cursor:not-allowed}
.swst{width:100%;font-weight:700;color:#94a3b8;white-space:nowrap;overflow:hidden;line-height:1.1;flex:none;text-align:center}
.gfill{height:100%;width:0;background:#38bdf8;border-radius:5px;transition:width .6s}
.sehat{color:#4ade80}.rusak{color:#f87171}.putus{color:#fbbf24}.error{color:#f472b6}
#dots{position:fixed;left:0;right:0;bottom:14px;display:flex;gap:8px;justify-content:center;z-index:5}
#dots i{width:11px;height:11px;border-radius:50%;background:#475569;display:block}
#dots i.on{background:#38bdf8}
.ctl{position:fixed;z-index:6;transition:opacity .4s}
body.hidecur .ctl{opacity:0;pointer-events:none}
#fs{top:14px;right:14px;background:#1e293bcc;color:#e2e8f0;border:1px solid #475569;
 border-radius:10px;padding:10px 16px;font-size:17px;cursor:pointer}
.edge{top:0;bottom:0;width:64px;display:flex;align-items:center;justify-content:center;
 font-size:44px;color:#e2e8f099;cursor:pointer;user-select:none}
#prev{left:0}#next{right:0}
#off{top:14px;left:14px;background:#7f1d1d;color:#fecaca;border-radius:10px;
 padding:8px 14px;font-size:15px;font-weight:700;display:none}
#toast{left:50%;bottom:44px;transform:translateX(-50%);background:#1e293bee;color:#e2e8f0;
 border:1px solid #475569;border-radius:10px;padding:9px 16px;font-size:15px;display:none}
#sname{top:14px;left:50%;transform:translateX(-50%);color:#94a3b8;font-size:15px;font-weight:700}
</style></head><body>
<div id="wrap"><div id="stage"></div></div>
<div id="off">⚠ Board tidak terjangkau</div>
<div id="sname" class="ctl"></div>
<button id="fs" class="ctl">⛶ Fullscreen</button>
<div id="prev" class="ctl edge">‹</div><div id="next" class="ctl edge">›</div>
<div id="dots" class="ctl"></div><div id="toast" class="ctl"></div>
<script>
"use strict";
const DEF={version:2,theme:"dark",screens:[{id:"utama",name:"Utama",widgets:[
 {type:"text",x:10,y:8,w:300,h:28,label:"SPD Monitor"},
 {type:"value",x:10,y:44,w:300,h:64,label:"Status SPD",bind:"spd.status"},
 {type:"value",x:10,y:118,w:145,h:52,label:"Kontak NO",bind:"spd.no"},
 {type:"value",x:165,y:118,w:145,h:52,label:"Kontak NC",bind:"spd.nc"},
 {type:"clock",x:10,y:180,w:145,h:48,bind:"time.hhmm"},
 {type:"value",x:165,y:180,w:145,h:48,label:"IP",bind:"wifi.ip"}]}]};
let layout=DEF,layoutRaw="",screens=DEF.screens,idx=0,st={},pauseUntil=0,els=[];
const $=id=>document.getElementById(id),stage=$("stage");
function toast(m){const t=$("toast");t.textContent=m;t.style.display="block";
 clearTimeout(t._h);t._h=setTimeout(()=>t.style.display="none",2600);}
function num(v,d){return (v===null||v===undefined||isNaN(v))?null:+v;}
function sensor(k){ // status datar (sensor_temp) atau bersarang (sensor.temp_c)
 if(st["sensor_"+k]!==undefined)return num(st["sensor_"+k]);
 if(st.sensor)return num(st.sensor[{temp:"temp_c",hum:"humidity",press:"pressure_hpa"}[k]]);
 return null;}
function pad2(n){return String(n).padStart(2,"0");}
const DAY_ID=["Minggu","Senin","Selasa","Rabu","Kamis","Jumat","Sabtu"];
function timeText(b){const d=new Date();
 const hm=pad2(d.getHours())+":"+pad2(d.getMinutes());
 if(b==="time.hhmm")return hm;
 if(b==="time.hhmmss")return hm+":"+pad2(d.getSeconds());
 const dt=pad2(d.getDate())+"-"+pad2(d.getMonth()+1)+"-"+d.getFullYear();
 if(b==="time.date")return dt;
 if(b==="time.day")return DAY_ID[d.getDay()];
 return DAY_ID[d.getDay()]+" "+dt+" "+hm;}
function wxNum(k){return st.weather?num(st.weather[k]):null;}
function airNum(k){return st.air?num(st.air[k]):null;}
function money(v){return (v===null||v===undefined)?"--":"$"+Math.round(v).toLocaleString("en-US");}
function gpioPin(b){const m=/^gpio\.(\d+)$/.exec(b||"");return m?+m[1]:-1;}
function bindText(b){
 const gp=gpioPin(b);
 if(gp>=0){if(reservedPin(gp))return "--";
  const v=st.gpio?st.gpio[gp]:undefined;
  return v===undefined?"--":(v?"ON":"OFF");}
 switch(b){
  case "spd.status":return st.status||"--";
  case "spd.no":return st.no_closed===undefined?"--":(st.no_closed?"TERTUTUP":"terbuka");
  case "spd.nc":return st.nc_closed===undefined?"--":(st.nc_closed?"TERTUTUP":"terbuka");
  case "sensor.temp":{const v=sensor("temp");return v===null?"--C":v.toFixed(1)+"C";}
  case "sensor.hum":{const v=sensor("hum");return v===null?"--%":Math.round(v)+"%";}
  case "sensor.press":{const v=sensor("press");return v===null?"--hPa":Math.round(v)+"hPa";}
  case "sensor.type":return st.sensor_type||"--";
  case "sensor.age":return (st.sensor_age_s===undefined||st.sensor_age_s<0)?"--":st.sensor_age_s+" dtk";
  case "board.temp":return st.board_temp===undefined?"--":Math.round(st.board_temp)+"C";
  case "board.heap":return st.heap_pct===undefined?"--":Math.round(st.heap_pct)+"%";
  case "board.heap_kb":return st.heap_kb===undefined?"--":st.heap_kb+"KB";
  case "board.uptime":return st.uptime||"--";
  case "board.uptime_s":return st.uptime_s===undefined?"--":st.uptime_s+" dtk";
  case "board.chip":return st.chip||"--";
  case "board.mac":return st.mac||"--";
  case "board.panel":return st.panel||"--";
  case "board.flash_mb":return st.flash_mb===undefined?"--":st.flash_mb+"MB";
  case "board.psram":return st.psram_mb?(st.psram_mb+"MB"):(st.psram?"ada":"tidak ada");
  case "wifi.ip":return st.ip||"--";
  case "wifi.rssi":return (st.rssi===undefined?"--":st.rssi+" dBm");
  case "wifi.ssid":return st.ssid||st.wifi||"--";
  case "wifi.status":return st.wifi_status||"--";
  case "time.hhmm":case "time.hhmmss":case "time.date":
  case "time.day":case "time.datetime":return timeText(b);
  case "mqtt.topic":return st.mqtt_topic||"--";
  case "mqtt.broker":return st.mqtt_broker||"--";
  case "mqtt.last":return (st.mqtt_last_age_s===undefined||st.mqtt_last_age_s<0)
   ?"--":((st.mqtt_last_ok?"OK ":"GAGAL ")+st.mqtt_last_age_s+" dtk lalu");
  case "weather.temp":return wxNum("temp")===null?"--C":wxNum("temp").toFixed(1)+"C";
  case "weather.hum":return wxNum("hum")===null?"--%":Math.round(wxNum("hum"))+"%";
  case "weather.cond":return (st.weather&&st.weather.cond)||"--";
  case "weather.wind":return wxNum("wind")===null?"--":wxNum("wind").toFixed(1)+" km/j";
  case "weather.city":return (st.weather&&st.weather.city)||"--";
  case "weather.today_max":return wxNum("today_max")===null?"--C":wxNum("today_max").toFixed(1)+"C";
  case "weather.today_min":return wxNum("today_min")===null?"--C":wxNum("today_min").toFixed(1)+"C";
  case "weather.tomorrow_cond":return (st.weather&&st.weather.tomorrow_cond)||"--";
  case "weather.tomorrow_max":return wxNum("tomorrow_max")===null?"--C":wxNum("tomorrow_max").toFixed(1)+"C";
  case "weather.tomorrow_min":return wxNum("tomorrow_min")===null?"--C":wxNum("tomorrow_min").toFixed(1)+"C";
  case "air.pm25":return airNum("pm25")===null?"--":Math.round(airNum("pm25"))+" ug/m3";
  case "air.pm10":return airNum("pm10")===null?"--":Math.round(airNum("pm10"))+" ug/m3";
  case "air.aqi":return airNum("aqi")===null?"--":String(Math.round(airNum("aqi")));
  case "crypto.btc":return money(st.crypto?st.crypto.btc:null);
  case "crypto.eth":return money(st.crypto?st.crypto.eth:null);
  case "dsp.vol":return st.dsp?num(st.dsp.vol).toFixed(1)+" dB":"--";
  case "dsp.eq1":case "dsp.eq2":case "dsp.eq3":case "dsp.eq4":case "dsp.eq5":
   return (st.dsp&&st.dsp.eq)?num(st.dsp.eq[+b.slice(6)-1]).toFixed(1)+" dB":"--";
  case "dsp.xo_freq":return st.dsp?Math.round(num(st.dsp.xo_freq))+" Hz":"--";
  case "dsp.mode":return st.dsp?(st.dsp.mode||"--"):"--";
  default:return "-";}}
function bindNum(b){
 const gp=gpioPin(b);
 if(gp>=0){const v=st.gpio?st.gpio[gp]:undefined;
  return v===undefined?null:(v?1:0);}
 switch(b){
  case "sensor.temp":return sensor("temp");
  case "sensor.hum":return sensor("hum");
  case "sensor.press":return sensor("press");
  case "sensor.age":return num(st.sensor_age_s);
  case "wifi.rssi":return num(st.rssi);
  case "board.temp":return num(st.board_temp);
  case "board.heap":return num(st.heap_pct);
  case "board.heap_kb":return num(st.heap_kb);
  case "board.uptime_s":return num(st.uptime_s);
  case "board.flash_mb":return num(st.flash_mb);
  case "weather.temp":return wxNum("temp");
  case "weather.hum":return wxNum("hum");
  case "weather.wind":return wxNum("wind");
  case "weather.today_max":return wxNum("today_max");
  case "weather.today_min":return wxNum("today_min");
  case "weather.tomorrow_max":return wxNum("tomorrow_max");
  case "weather.tomorrow_min":return wxNum("tomorrow_min");
  case "air.pm25":return airNum("pm25");
  case "air.pm10":return airNum("pm10");
  case "air.aqi":return airNum("aqi");
  case "crypto.btc":return st.crypto?num(st.crypto.btc):null;
  case "crypto.eth":return st.crypto?num(st.crypto.eth):null;
  case "dsp.vol":return st.dsp?num(st.dsp.vol):null;
  case "dsp.eq1":case "dsp.eq2":case "dsp.eq3":case "dsp.eq4":case "dsp.eq5":
   return (st.dsp&&st.dsp.eq)?num(st.dsp.eq[+b.slice(6)-1]):null;
  case "dsp.xo_freq":return st.dsp?num(st.dsp.xo_freq):null;
  default:return null;}}
function normalize(l){
 if(l&&Array.isArray(l.screens)&&l.screens.length)
  return{screens:l.screens,theme:l.theme||"dark",bg:l.bg_color||""};
 if(l&&Array.isArray(l.widgets))
  return{screens:[{id:"utama",name:"Utama",widgets:l.widgets}],theme:l.theme||"dark",bg:l.bg_color||""};
 return{screens:DEF.screens,theme:"dark",bg:""};}
function hexOk(c){return typeof c==="string"&&/^#[0-9a-fA-F]{6}$/.test(c);}
function reservedPin(p){return [10,11,12,13,14,15,17,18,21,48,19,20,43,44].includes(p)
 ||p<1||p>48||(p>=26&&p<=32);}
const _mc=document.createElement("canvas").getContext("2d");
function textW(el,txt,fs){const cs=getComputedStyle(el);
 let t=txt;
 if(cs.textTransform==="uppercase")t=t.toUpperCase();
 else if(cs.textTransform==="lowercase")t=t.toLowerCase();
 _mc.font=cs.fontStyle+" "+cs.fontWeight+" "+fs+"px "+cs.fontFamily;
 try{_mc.letterSpacing="0px";}catch(e){}
 const ls=cs.letterSpacing==="normal"?0:(parseFloat(cs.letterSpacing)||0);
 return _mc.measureText(t).width+ls*Math.max(0,t.length-1);}
function fitFont(el,base,maxW){ // shrink iteratif sampai muat; min 6px desain,
 // ellipsis hanya bila di 6px pun masih overflow. Ukur via canvas:
 // scrollWidth elemen ellipsis/flex tidak mencerminkan lebar teks asli.
 if(el._full===undefined||el.textContent!==el._shown)el._full=el.textContent;
 // target 94% lebar dalam: margin aman thd beda ukur canvas vs render CSS
 // (font-weight/letter-spacing/padding/box-sizing/scale transform).
 const target=Math.max(1,maxW*0.94);
 let txt=el._full,fs=Math.max(6,base);
 while(fs>6&&textW(el,txt,fs)>target)fs=Math.max(6,fs-0.5);
 if(textW(el,txt,fs)>target){let t=txt;
  while(t.length>1&&textW(el,t+"\u2026",fs)>target)t=t.slice(0,-1);
  txt=t+"\u2026";}
 el.textContent=txt;el._shown=txt;el.style.fontSize=fs+"px";
 // Guard akhir DOM asli: shrink sampai tidak overflow tepi kanan.
 for(let i=0;i<80&&fs>6&&el.clientWidth>0&&el.scrollWidth>el.clientWidth;i++){
  fs=Math.max(6,fs-0.5);el.style.fontSize=fs+"px";}
 if(el.clientWidth>0&&el.scrollWidth>el.clientWidth){
  let t=el._full;
  while(t.length>1){t=t.slice(0,-1);el.textContent=t+"\u2026";
   if(el.scrollWidth<=el.clientWidth)break;}
  el._shown=el.textContent;}
 return fs;}
function render(){
 const n=normalize(layout);screens=n.screens;
 stage.className=n.theme==="light"?"light":"";
 stage.style.background=hexOk(n.bg)?n.bg:"";
 if(idx>=screens.length)idx=0; if(idx<0)idx=screens.length-1;
 stage.innerHTML="";els=[];
 const ws=screens[idx].widgets||[];
 ws.forEach(w=>{
  const d=document.createElement("div");d.className="w";
  d.style.left=(w.x||0)+"px";d.style.top=(w.y||0)+"px";
  d.style.width=(w.w||100)+"px";d.style.height=(w.h||40)+"px";
  const e={w:w};
  if(hexOk(w.bg_color))d.style.background=w.bg_color;
  if(w.type==="switch"){
   const pin=+(((w.action||{}).pin)??4);
   const W=w.w||100,H=w.h||40;
   const row=document.createElement("div");row.className="swrow";
   const lb=document.createElement("div");lb.className="swlb";
   lb.textContent=w.label||"Switch";
   const lbFs=w.font_size?w.font_size:Math.max(8,Math.min(20,H*0.24));
   lb.style.fontSize=lbFs+"px";
   if(hexOk(w.color))lb.style.color=w.color;
   const pill=document.createElement("div");pill.className="pill";
   const pillW=Math.max(24,Math.min(W*0.74,H*1.35));
   const pillH=Math.max(13,Math.min(H*0.38,pillW*0.55));
   pill.style.width=pillW+"px";pill.style.height=pillH+"px";
   pill.appendChild(document.createElement("i"));
   if(reservedPin(pin)){pill.classList.add("dis");pill.title="Pin cadangan, switch dinonaktifkan";}
   else pill.onclick=async ev=>{ev.stopPropagation();pause();
    try{toast(await(await fetch("/api/gpio?pin="+pin+"&mode=toggle")).text());poll();}
    catch(err){toast("Gagal: board tidak terjangkau");}};
   const stt=document.createElement("div");stt.className="swst";
   const stFs=Math.max(6,Math.min(13,H*0.18));
   stt.style.fontSize=stFs+"px";
   lb.style.minHeight=(H*0.24)+"px";stt.style.minHeight=(H*0.18)+"px";
   row.appendChild(lb);row.appendChild(pill);row.appendChild(stt);d.appendChild(row);
   e.pill=pill;e.pin=pin;e.swlb=lb;e.lbFs=lbFs;e.swst=stt;e.stFs=stFs;
  }else if(w.type==="button"){
   const b=document.createElement("button");
   b.textContent=w.label||"Button";
   b.style.fontSize=(w.font_size?w.font_size:Math.max(9,Math.min(24,(w.h||40)*0.42)))+"px";
   if(hexOk(w.accent))b.style.background=w.accent;
   if(hexOk(w.color))b.style.color=w.color;
   const a=(w.action&&w.action.action)||(w.action&&w.action.backlight?"backlight.toggle":"");
   if(a==="gpio.toggle"||a==="gpio.set"){
    const p=+((w.action||{}).pin);
    if(reservedPin(p)){
     b.disabled=true;b.title="Pin cadangan, aksi dinonaktifkan";}}
   b.onclick=ev=>{ev.stopPropagation();pause();doAction(w);};
   d.appendChild(b);e.btn=b;
  }else{
   const W=w.w||100,H=w.h||40;
   const isText=!w.bind; // text tanpa bind: label = isi, jangan dobel
   let labelRow=0;
   if(w.label&&!isText){const lb=document.createElement("div");lb.className="lb";
    lb.textContent=w.label;
    const lbFs=Math.max(7,Math.min(18,H*0.22));
    lb.style.fontSize=lbFs+"px";lb.style.lineHeight="1.15";
    labelRow=lbFs*1.15+3;
    if(hexOk(w.accent))lb.style.color=w.accent;
    d.appendChild(lb);e.lb=lb;e.lbFs=lbFs;}
   const vl=document.createElement("div");vl.className="vl";
   const big=(w.type==="clock"||w.bind==="spd.status");
   const availH=Math.max(10,H-labelRow-10-(w.type==="gauge"?Math.max(8,H*0.2)+6:0));
   e.baseFs=w.font_size?Math.min(w.font_size,availH)
                        :(big?Math.min(46,availH*0.92):Math.min(32,availH*0.85));
   e.baseFs=Math.max(8,e.baseFs);
   vl.style.fontSize=e.baseFs+"px";
   if(hexOk(w.color))vl.style.color=w.color;
   d.appendChild(vl);e.vl=vl;
   if(w.type==="gauge"){const bar=document.createElement("div");bar.className="gbar";
    bar.style.height=Math.max(6,Math.min(18,H*0.18))+"px";
    bar.style.bottom=Math.max(4,H*0.09)+"px";
    const f=document.createElement("div");f.className="gfill";
    if(hexOk(w.accent))f.style.background=w.accent;
    bar.appendChild(f);d.appendChild(bar);e.fill=f;}
  }
  stage.appendChild(d);els.push(e);});
 $("sname").textContent=screens.length>1?(screens[idx].name||screens[idx].id||""):"";
 const dots=$("dots");dots.innerHTML="";
 if(screens.length>1)screens.forEach((s,i)=>{const i2=document.createElement("i");
  if(i===idx)i2.className="on";dots.appendChild(i2);});
 $("prev").style.display=$("next").style.display=screens.length>1?"flex":"none";
 update();requestAnimationFrame(update);}
function update(){
 els.forEach(e=>{
  const w=e.w;
  if(e.pill){const on=!!(st.gpio&&st.gpio[e.pin]);
   e.pill.classList.toggle("on",on);
   e.pill.style.background=on&&hexOk(w.accent)?w.accent:"";
   if(e.swst){e.swst.textContent="GPIO"+e.pin+" "+(on?"ON":"OFF");
    fitFont(e.swst,e.stFs||9,(w.w||100)-16);}
   if(e.swlb)fitFont(e.swlb,e.lbFs||12,(w.w||100)-16);
   return;}
  if(e.lb)fitFont(e.lb,e.lbFs||10,(w.w||100)-16);
  if(e.btn){fitFont(e.btn,w.font_size?w.font_size
    :Math.max(9,Math.min(24,(w.h||40)*0.42)),(w.w||100)-28);return;}
  if(!e.vl)return;
  const txt=w.bind?bindText(w.bind):(w.label||"");
  e.vl.textContent=txt;
  e.vl.className="vl"+(w.bind==="spd.status"&&!hexOk(w.color)?" "+
   ({SEHAT:"sehat",RUSAK:"rusak",PUTUS:"putus"}[st.status]||"error"):"");
  fitFont(e.vl,e.baseFs||20,(w.w||100)-16);
  if(e.fill){const v=bindNum(w.bind),mn=(w.min??0),mx=(w.max??100);
   let f=(v===null||mx<=mn)?0:(v-mn)/(mx-mn);
   e.fill.style.width=(Math.max(0,Math.min(1,f))*100)+"%";}});}
async function doAction(w){
 const a=w.action||{},act=a.action||(a.backlight?"backlight.toggle":"");
 try{
  if(act==="backlight.toggle"){document.body.classList.toggle("dim");
   toast(document.body.classList.contains("dim")?"Layar diredupkan":"Layar normal");}
  else if(act==="screen.next"){idx=(idx+1)%screens.length;render();}
  else if(act==="screen.prev"){idx=(idx-1+screens.length)%screens.length;render();}
  else if(act==="screen.goto"){const i=screens.findIndex(s=>s.id===a.target);
   if(i>=0){idx=i;render();}else toast("Screen tujuan tidak ada: "+a.target);}
  else if(act==="gpio.set"){
   const r=await(await fetch("/api/gpio?pin="+a.pin+"&value="+(a.value?1:0))).text();
   toast(r);}
  else if(act==="gpio.toggle"){
   const r=await(await fetch("/api/gpio?pin="+a.pin+"&mode=toggle")).text();toast(r);}
  else if(act==="mqtt.publish"){
   const q="/api/mqtt?publish=1&ptopic="+encodeURIComponent(a.topic||"espscope/button")
    +"&ppayload="+encodeURIComponent(a.payload||"tap");
   toast(await(await fetch(q)).text());}
  else toast("Aksi tidak dikenal: "+(act||"(kosong)"));
 }catch(e){toast("Gagal: board tidak terjangkau");}}
function pause(){pauseUntil=Date.now()+30000;}
function go(d){if(screens.length<2)return;pause();
 idx=(idx+d+screens.length)%screens.length;render();}
$("prev").onclick=()=>go(-1);$("next").onclick=()=>go(1);
document.addEventListener("click",pause);
document.addEventListener("keydown",e=>{
 if(e.key==="ArrowRight")go(1);else if(e.key==="ArrowLeft")go(-1);
 else if(e.key==="f"||e.key==="F")toggleFs();});
function toggleFs(){if(document.fullscreenElement)document.exitFullscreen();
 else document.documentElement.requestFullscreen().catch(()=>{});}
$("fs").onclick=e=>{e.stopPropagation();toggleFs();};
let curT=null;
document.addEventListener("mousemove",()=>{document.body.classList.remove("hidecur");
 clearTimeout(curT);curT=setTimeout(()=>document.body.classList.add("hidecur"),3000);});
function fit(){const s=Math.min(innerWidth/320,innerHeight/240);
 stage.style.transform="scale("+s+")";if(els.length)update();}
if(document.fonts&&document.fonts.ready)document.fonts.ready.then(()=>{if(els.length)update();});
addEventListener("resize",fit);
async function loadLayout(){
 try{const r=await fetch("/layout");if(!r.ok)throw 0;
  const t=await r.text();JSON.parse(t);
  if(t!==layoutRaw){layoutRaw=t;layout=JSON.parse(t);render();}
 }catch(e){if(!layoutRaw){layout=DEF;render();}}}
async function poll(){
 try{const r=await fetch("/api/status");if(!r.ok)throw 0;
  st=await r.json();$("off").style.display="none";
  if(st.panel)document.title=st.panel+" — ESPScope Display";update();
 }catch(e){$("off").style.display="block";}}
fit();render();loadLayout();poll();
setInterval(poll,2000);setInterval(loadLayout,15000);setInterval(update,1000);
setInterval(()=>{if(screens.length>1&&Date.now()>pauseUntil){
 idx=(idx+1)%screens.length;render();}},10000);
</script></body></html>)HTML";

#ifndef WITH_LCD
// Tanpa LCD: layout tetap bisa disimpan/dibaca untuk Display Mode TV.
// Validasi ringan (tanpa ArduinoJson): JSON object, ukuran wajar.
#include <LittleFS.h>
static const char DEFAULT_LAYOUT_JSON[] PROGMEM =
  "{\"version\":2,\"theme\":\"dark\",\"screens\":[{\"id\":\"utama\",\"name\":\"Utama\",\"widgets\":["
  "{\"type\":\"text\",\"x\":10,\"y\":8,\"w\":300,\"h\":28,\"label\":\"SPD Monitor\"},"
  "{\"type\":\"value\",\"x\":10,\"y\":44,\"w\":300,\"h\":64,\"label\":\"Status SPD\",\"bind\":\"spd.status\"},"
  "{\"type\":\"value\",\"x\":10,\"y\":118,\"w\":145,\"h\":52,\"label\":\"Kontak NO\",\"bind\":\"spd.no\"},"
  "{\"type\":\"value\",\"x\":165,\"y\":118,\"w\":145,\"h\":52,\"label\":\"Kontak NC\",\"bind\":\"spd.nc\"},"
  "{\"type\":\"clock\",\"x\":10,\"y\":180,\"w\":145,\"h\":48,\"bind\":\"time.hhmm\"},"
  "{\"type\":\"value\",\"x\":165,\"y\":180,\"w\":145,\"h\":48,\"label\":\"IP\",\"bind\":\"wifi.ip\"}]}]}";
static void layoutRoutesLite() {
  server.on("/layout", HTTP_GET, []() {
    if (LittleFS.begin(true) && LittleFS.exists("/layout.json")) {
      File f = LittleFS.open("/layout.json", "r");
      String body = f.readString();
      f.close();
      if (!body.isEmpty()) { server.send(200, "application/json", body); return; }
    }
    server.send_P(200, "application/json", DEFAULT_LAYOUT_JSON);
  });
  server.on("/layout", HTTP_POST, []() {
    String body = server.arg("plain");
    body.trim();
    if (body.length() < 2 || body.length() > 32768 || body[0] != '{') {
      server.send(400, "text/plain", "JSON tidak valid");
      return;
    }
    if (LittleFS.begin(true)) {
      File f = LittleFS.open("/layout.json", "w");
      f.print(body);
      f.close();
    }
    addLog("layout diterima untuk Display Mode (" + String(body.length()) + " byte)");
    server.send(200, "text/plain", "OK");
  });
}
#endif

static String configPage() {
  String h = "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>";
  h += "<body style='font-family:system-ui;background:#0f172a;color:#e2e8f0;padding:20px'>";
  h += "<h2>Pengaturan " + htmlEscape(cfgName) + "</h2><form method=POST action=/save>";
  h += "Nama board (muncul di alert Telegram, maks 32 karakter)<br><input name=name maxlength=32 value='" + htmlEscape(cfgName) + "' style='width:100%;padding:8px'><br><br>";
  h += "SSID WiFi<br><input name=ssid value='" + cfgSsid + "' style='width:100%;padding:8px'><br><br>";
  h += "Password WiFi<br><input name=pass type=password style='width:100%;padding:8px' placeholder='(kosongkan = tetap)'><br><br>";
  h += "Webhook URL (POST JSON saat status berubah, opsional)<br><input name=hook value='" + cfgWebhook + "' style='width:100%;padding:8px'><br><br>";
  h += "Telegram bot token (dari @BotFather, kosongkan = tetap)<br><input name=tg_token type=password style='width:100%;padding:8px' placeholder='" + String(telegramConfigured() ? "sudah tersimpan" : "123456:ABC...") + "'><br><br>";
  h += "Telegram chat ID<br><input name=tg_chat value='" + cfgTgChat + "' style='width:100%;padding:8px'><br><br>";
  h += "<button style='padding:10px 20px'>Simpan &amp; restart</button></form>";
  h += "<form method=POST action=/api/telegram/test><button style='padding:10px 20px'>🔔 Kirim pesan test Telegram</button></form>";
  h += "<p>Alert Telegram terkirim otomatis saat status berubah (butuh WiFi konek internet).</p>";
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
// Bind tersedia: katalog lengkap di bindText() di bawah (SPD/sensor/board/
// WiFi/waktu/gpio.N/mqtt), sama dengan dropdown editor desktop.
static bool gpioAllowed(int pin);
static String mqttPublishTo(const String& topic, const String& payload);
#ifdef WITH_LCD
#include <TFT_eSPI.h>
#include <ArduinoJson.h>
#include <LittleFS.h>
#include <Wire.h>
#include <time.h>
#include <esp_wifi.h>  // cipher pairwise dari record scan (flag TKIP)

static TFT_eSPI tft = TFT_eSPI();
static String layoutJson;
static bool blOn = true;
static int layoutScreenIdx = 0;  // screen aktif (layout v2 multi-screen)
static const int PIN_BL = 48;
// Layar WiFi Scan: scan async berkala, auto-rotate dengan layout
static bool wifiScanShowing = false;  // true bila layar scan/detail tampil
static bool wifiScanRunning = false;
static uint32_t wifiScanLastStart = 0;
static uint32_t wifiScreenToggle = 0;
static int wifiScanCount = -1;
// UI WiFi interaktif defensif: layout <-> scan <-> detail (audit saja,
// tanpa cracking/handshake/deauth/connect-password).
enum WifiUiMode { WIFI_UI_LAYOUT, WIFI_UI_SCAN, WIFI_UI_DETAIL };
static WifiUiMode wifiUiMode = WIFI_UI_LAYOUT;
static int wifiSel = 0;                    // pilihan di daftar scan
static uint32_t wifiLastInteract = 0;      // input terakhir (BOOT/touch)
struct WifiScanEntry {
  String ssid; String bssid; int rssi; int channel; int enc; int cipher;
  bool hidden; bool dupSsid; int chanCount;
};
static WifiScanEntry wifiScanList[8];
static int wifiScanListN = 0;
static WifiScanEntry wifiDetail;           // snapshot AP yang dibuka
static bool wifiDetailValid = false;

static const char DEFAULT_LAYOUT[] PROGMEM = R"JSON(
{"device":"esp32s3-n8r2-lcd","screen":"SPD","theme":"dark","widgets":[
 {"type":"text","x":10,"y":8,"w":300,"h":28,"label":"SPD Monitor"},
 {"type":"value","x":10,"y":44,"w":300,"h":64,"label":"Status SPD","bind":"spd.status"},
 {"type":"value","x":10,"y":118,"w":145,"h":52,"label":"Kontak NO","bind":"spd.no"},
 {"type":"value","x":165,"y":118,"w":145,"h":52,"label":"Kontak NC","bind":"spd.nc"},
 {"type":"clock","x":10,"y":180,"w":145,"h":48,"bind":"time.hhmm"},
 {"type":"value","x":165,"y":180,"w":145,"h":48,"label":"IP","bind":"wifi.ip"}
]})JSON";

// Katalog binding layout (parity dengan editor desktop BINDINGS):
// spd.status spd.no spd.nc sensor.temp sensor.hum sensor.press sensor.type
// sensor.age board.temp board.heap board.heap_kb board.uptime board.uptime_s
// board.chip board.mac board.panel board.flash_mb board.psram wifi.ip
// wifi.rssi wifi.ssid wifi.status time.hhmm time.hhmmss time.date time.day
// time.datetime gpio.4 gpio.5 gpio.16 gpio.35 (dinamis gpio.N) mqtt.topic
// mqtt.broker mqtt.last weather.temp weather.hum weather.cond weather.wind
// weather.city weather.today_max weather.today_min weather.tomorrow_cond
// weather.tomorrow_max weather.tomorrow_min air.pm25 air.pm10 air.aqi
// crypto.btc crypto.eth dsp.vol dsp.eq1 dsp.eq2 dsp.eq3 dsp.eq4 dsp.eq5
// dsp.xo_freq dsp.mode (board DSP terpisah, di sini --)
static int gpioBindPin(const String& bind) {
  if (!bind.startsWith("gpio.")) return -1;
  String n = bind.substring(5);
  if (n.isEmpty()) return -1;
  for (size_t i = 0; i < n.length(); i++)
    if (!isdigit((unsigned char)n[i])) return -1;
  return n.toInt();
}
static String bindText(const String& bind) {
  int gp = gpioBindPin(bind);
  if (gp >= 0) {
    int v = gpioBindVal(gp);
    return v < 0 ? String("--") : String(v ? "ON" : "OFF");
  }
  if (bind == "spd.status") return state;
  if (bind == "spd.no") return noClosed ? "TERTUTUP" : "terbuka";
  if (bind == "spd.nc") return ncClosed ? "TERTUTUP" : "terbuka";
  if (bind == "sensor.temp") return isnan(sensorTemp) ? String("--C") : String(sensorTemp, 1) + "C";
  if (bind == "sensor.hum") return isnan(sensorHum) ? String("--%") : String(sensorHum, 0) + "%";
  if (bind == "sensor.press") return isnan(sensorPress) ? String("--hPa") : String(sensorPress, 0) + "hPa";
  if (bind == "sensor.type") return sensorType.isEmpty() ? String("--") : sensorType;
  if (bind == "sensor.age") return sensorAgeS() < 0 ? String("--") : String(sensorAgeS()) + " dtk";
  if (bind == "board.temp") return String(temperatureRead(), 0) + "C";
  if (bind == "board.heap") return String((int)heapPct()) + "%";
  if (bind == "board.heap_kb") return String(ESP.getFreeHeap() / 1024) + "KB";
  if (bind == "board.uptime") return uptimeStr();
  if (bind == "board.uptime_s") return String(uptimeSec()) + " dtk";
  if (bind == "board.chip") return String(ESP.getChipModel());
  if (bind == "board.mac") return WiFi.macAddress();
  if (bind == "board.panel") return cfgName;
  if (bind == "board.flash_mb") return String(ESP.getFlashChipSize() / 1048576) + "MB";
  if (bind == "board.psram")
    return ESP.getPsramSize() ? String(ESP.getPsramSize() / 1048576) + "MB"
                              : String("tidak ada");
  if (bind == "wifi.ip") return ipStr();
  if (bind == "wifi.rssi") return String(wifiUp() ? WiFi.RSSI() : 0) + " dBm";
  if (bind == "wifi.ssid") return ssidStr();
  if (bind == "wifi.status") return wifiUp() ? "terhubung" : "AP saja";
  if (bind.startsWith("time.")) return timeBind(bind);
  if (bind == "mqtt.topic") return mqttTopic;
  if (bind == "mqtt.broker") return mqttBroker.isEmpty() ? String("--") : mqttBroker;
  if (bind == "mqtt.last") return mqttLastStr();
  if (bind == "weather.temp") return isnan(wxTemp) ? String("--C") : String(wxTemp, 1) + "C";
  if (bind == "weather.hum") return isnan(wxHum) ? String("--%") : String(wxHum, 0) + "%";
  if (bind == "weather.cond") return wxCond(wxCode);
  if (bind == "weather.wind") return isnan(wxWind) ? String("--") : String(wxWind, 1) + " km/j";
  if (bind == "weather.city") return wxCity;
  if (bind == "weather.today_max") return isnan(wxTodayMax) ? String("--C") : String(wxTodayMax, 1) + "C";
  if (bind == "weather.today_min") return isnan(wxTodayMin) ? String("--C") : String(wxTodayMin, 1) + "C";
  if (bind == "weather.tomorrow_cond") return wxCond(wxTomCode);
  if (bind == "weather.tomorrow_max") return isnan(wxTomMax) ? String("--C") : String(wxTomMax, 1) + "C";
  if (bind == "weather.tomorrow_min") return isnan(wxTomMin) ? String("--C") : String(wxTomMin, 1) + "C";
  if (bind == "air.pm25") return isnan(airPm25) ? String("--") : String(airPm25, 0) + " ug/m3";
  if (bind == "air.pm10") return isnan(airPm10) ? String("--") : String(airPm10, 0) + " ug/m3";
  if (bind == "air.aqi") return isnan(airAqi) ? String("--") : String(airAqi, 0);
  if (bind == "crypto.btc") return moneyStr(cryptoBtc);
  if (bind == "crypto.eth") return moneyStr(cryptoEth);
  if (bind == "dsp.vol" || bind == "dsp.eq1" || bind == "dsp.eq2" ||
      bind == "dsp.eq3" || bind == "dsp.eq4" || bind == "dsp.eq5" ||
      bind == "dsp.xo_freq" || bind == "dsp.mode") return "--";
  return "-";
}

static float bindNum(const String& bind) {
  int gp = gpioBindPin(bind);
  if (gp >= 0) { int v = gpioBindVal(gp); return v < 0 ? 0 : v; }
  if (bind == "sensor.temp") return isnan(sensorTemp) ? 0 : sensorTemp;
  if (bind == "sensor.hum") return isnan(sensorHum) ? 0 : sensorHum;
  if (bind == "sensor.press") return isnan(sensorPress) ? 0 : sensorPress;
  if (bind == "sensor.age") return sensorAgeS() < 0 ? 0 : sensorAgeS();
  if (bind == "board.temp") return temperatureRead();
  if (bind == "board.heap") return heapPct();
  if (bind == "board.heap_kb") return ESP.getFreeHeap() / 1024;
  if (bind == "board.uptime_s") return uptimeSec();
  if (bind == "board.flash_mb") return ESP.getFlashChipSize() / 1048576;
  if (bind == "wifi.rssi") return wifiUp() ? WiFi.RSSI() : 0;
  if (bind == "weather.temp") return isnan(wxTemp) ? 0 : wxTemp;
  if (bind == "weather.hum") return isnan(wxHum) ? 0 : wxHum;
  if (bind == "weather.wind") return isnan(wxWind) ? 0 : wxWind;
  if (bind == "weather.today_max") return isnan(wxTodayMax) ? 0 : wxTodayMax;
  if (bind == "weather.today_min") return isnan(wxTodayMin) ? 0 : wxTodayMin;
  if (bind == "weather.tomorrow_max") return isnan(wxTomMax) ? 0 : wxTomMax;
  if (bind == "weather.tomorrow_min") return isnan(wxTomMin) ? 0 : wxTomMin;
  if (bind == "air.pm25") return isnan(airPm25) ? 0 : airPm25;
  if (bind == "air.pm10") return isnan(airPm10) ? 0 : airPm10;
  if (bind == "air.aqi") return isnan(airAqi) ? 0 : airAqi;
  if (bind == "crypto.btc") return isnan(cryptoBtc) ? 0 : cryptoBtc;
  if (bind == "crypto.eth") return isnan(cryptoEth) ? 0 : cryptoEth;
  if (bind == "dsp.vol" || bind == "dsp.eq1" || bind == "dsp.eq2" ||
      bind == "dsp.eq3" || bind == "dsp.eq4" || bind == "dsp.eq5" ||
      bind == "dsp.xo_freq") return 0;
  return 0;
}

// "#RRGGBB" -> RGB565; false bila format salah (pakai warna tema)
static bool hex565(const String& hex, uint16_t& out) {
  if (hex.length() != 7 || hex[0] != '#') return false;
  char* end = nullptr;
  long v = strtol(hex.c_str() + 1, &end, 16);
  if (!end || *end != '\0') return false;
  out = tft.color565((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF);
  return true;
}
// Font TFT terdekat untuk ukuran px yang diminta (font bawaan TFT_eSPI):
// 2=16px, 4=26px, 6=48px (angka), 7=48px 7-seg, 8=75px (angka)
static int fontForPx(int px, bool numeric) {
  if (px <= 20) return 2;
  if (px <= 36) return 4;
  if (numeric) return px <= 60 ? 6 : 8;
  return 4;  // teks non-angka maks font 4 yang lengkap
}
// Kecilkan font sampai teks muat lebar widget (auto-fit)
static int fitFont(const String& txt, int font, int maxW) {
  maxW = (int)(maxW * 0.94f);  // margin aman tepi kanan
  while (font > 1 && tft.textWidth(txt, font) > maxW)
    font = (font == 8 || font == 7 || font == 6) ? 4 : (font == 4 ? 2 : 1);
  return font;
}
// Ellipsis hanya bila font terkecil pun masih overflow lebar dalam widget
static String fitText(const String& txt, int font, int maxW) {
  maxW = (int)(maxW * 0.94f);  // margin aman tepi kanan
  if (tft.textWidth(txt, font) <= maxW) return txt;
  String t = txt;
  while (t.length() > 1 && tft.textWidth(t + "..", font) > maxW)
    t.remove(t.length() - 1);
  return t + "..";
}
static bool numericText(const String& t) {
  for (size_t i = 0; i < t.length(); i++) {
    char c = t[i];
    if (!(isdigit((unsigned char)c) || c == ':' || c == '.' || c == '-' ||
          c == '%' || c == 'C'))
      return false;
  }
  return t.length() > 0;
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
  if (wifiScanShowing) return;  // layar WiFi Scan sedang tampil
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
  hex565(doc["bg_color"] | "", bg);  // warna latar layout custom
  tft.fillScreen(bg);
  for (JsonObject w : layoutCurrentWidgets(doc)) {
    String type = w["type"] | "text";
    int x = w["x"] | 0, y = w["y"] | 0, ww = w["w"] | 100, hh = w["h"] | 40;
    String label = w["label"] | "";
    String bind = w["bind"] | "";
    uint16_t wPanel = panel, wFg = fg, wAccent = accent;
    hex565(w["bg_color"] | "", wPanel);
    hex565(w["color"] | "", wFg);
    hex565(w["accent"] | "", wAccent);
    int fontPx = w["font_size"] | 0;  // 0 = auto proporsional
    tft.fillRoundRect(x, y, ww, hh, 6, wPanel);
    if (type == "switch") {
      int pin = w["action"]["pin"] | 4;
      bool on = digitalRead(pin) == HIGH;
      String lb = label.isEmpty() ? "Switch" : label;
      int lf = fitFont(lb, fontPx > 0 ? fontForPx(fontPx, false)
                                      : (hh >= 56 ? 4 : 2), ww - 12);
      tft.setTextColor(wFg, wPanel);
      tft.drawCentreString(fitText(lb, lf, ww - 12), x + ww / 2, y + 4, lf);
      int pillW = max(24, min((int)(ww * 0.74), (int)(hh * 1.35)));
      int pillH = max(13, min((int)(hh * 0.38), (int)(pillW * 0.55)));
      int px = x + (ww - pillW) / 2, py = y + (hh - pillH) / 2 + 4;
      tft.fillRoundRect(px, py, pillW, pillH, pillH / 2,
                        on ? wAccent : (uint16_t)0x6B4D);
      int knobR = max(5, pillH / 2 - 3);
      tft.fillCircle(on ? px + pillW - pillH / 2 : px + pillH / 2,
                     py + pillH / 2, knobR, TFT_WHITE);
      String stTxt = String("GPIO") + pin + (on ? " ON" : " OFF");
      int sf = fitFont(stTxt, 2, ww - 12);
      tft.setTextColor(wAccent, wPanel);
      tft.drawCentreString(fitText(stTxt, sf, ww - 12),
                           x + ww / 2, y + hh - (sf == 1 ? 11 : 16), sf);
      continue;
    }
    bool isText = bind.isEmpty() && type != "button" && type != "gauge";
    int labelRow = 0;
    if (!label.isEmpty() && type != "button" && !isText) {
      int lf = fitFont(label, hh >= 72 ? 4 : 2, ww - 12);
      labelRow = (lf == 4 ? 28 : 18);
      tft.setTextColor(wAccent, wPanel);
      tft.drawString(fitText(label, lf, ww - 12), x + 6, y + 4, lf);
    }
    if (type == "gauge") {
      float mn = w["min"] | 0, mx = w["max"] | 100;
      float v = bindNum(bind);
      float frac = mx > mn ? (v - mn) / (mx - mn) : 0;
      if (frac < 0) frac = 0;
      if (frac > 1) frac = 1;
      int barH = max(6, min(18, (int)(hh * 0.18)));
      tft.drawRoundRect(x + 8, y + hh - barH - 6, ww - 16, barH, 4, wFg);
      tft.fillRoundRect(x + 9, y + hh - barH - 5,
                        (int)((ww - 18) * frac), barH - 2, 4, wAccent);
      String gv = bindText(bind);
      int avail = hh - labelRow - barH - 12;
      int gf = fontPx > 0 ? fontForPx(fontPx, numericText(gv)) : 4;
      if (avail < 30) gf = 2;
      gf = fitFont(gv, gf, ww - 12);
      tft.setTextColor(wFg, wPanel);
      tft.drawString(fitText(gv, gf, ww - 12), x + 6, y + labelRow + 4, gf);
    } else if (type == "button") {
      tft.fillRoundRect(x + 3, y + 3, ww - 6, hh - 6, 6, wAccent);
      String lb = label.isEmpty() ? "Button" : label;
      int bf = fitFont(lb, fontPx > 0 ? fontForPx(fontPx, false) : 4, ww - 12);
      uint16_t bc = TFT_WHITE;
      hex565(w["color"] | "", bc);
      tft.setTextColor(bc, wAccent);
      tft.drawCentreString(fitText(lb, bf, ww - 12), x + ww / 2, y + hh / 2 - 10, bf);
    } else {
      String val = bind.isEmpty() ? label : bindText(bind);
      bool customColor = hex565(w["color"] | "", wFg);
      uint16_t c = (bind == "spd.status" && !customColor) ? statusColor565() : wFg;
      tft.setTextColor(c, wPanel);
      int font;
      if (fontPx > 0) font = fontForPx(fontPx, numericText(val));
      else font = (type == "clock" || bind == "spd.status") ? 6 : 4;
      int avail = hh - labelRow - 8;  // nilai tidak menimpa label
      if (avail < 52 && font >= 6) font = 4;
      if (avail < 30) font = 2;
      font = fitFont(val, font, ww - 12);
      tft.drawString(fitText(val, font, ww - 12), x + 6, y + labelRow + 4, font);
    }
  }
}

// Siapkan pin switch dari layout: OUTPUT + catat level sekarang ke /api/status
static void registerSwitchPins(JsonDocument& doc);
static void registerSwitchPinsFromJson() {
  JsonDocument doc;
  if (!deserializeJson(doc, layoutJson)) registerSwitchPins(doc);
}

static const char* wifiEncShort(int enc) {
  switch (enc) {
    case WIFI_AUTH_OPEN: return "OPEN";
    case WIFI_AUTH_WEP: return "WEP";
    case WIFI_AUTH_WPA_PSK: return "WPA";
    case WIFI_AUTH_WPA2_PSK: return "WPA2";
    case WIFI_AUTH_WPA_WPA2_PSK: return "WPA/2";
    case WIFI_AUTH_WPA2_ENTERPRISE: return "WPA2-E";
    case WIFI_AUTH_WPA3_PSK: return "WPA3";
    case WIFI_AUTH_WPA2_WPA3_PSK: return "WPA2/3";
    default: return "?";
  }
}
static const char* wifiEncFull(int enc) {
  switch (enc) {
    case WIFI_AUTH_OPEN: return "Open (tanpa enkripsi)";
    case WIFI_AUTH_WEP: return "WEP (lemah)";
    case WIFI_AUTH_WPA_PSK: return "WPA1-PSK (lemah)";
    case WIFI_AUTH_WPA2_PSK: return "WPA2-PSK";
    case WIFI_AUTH_WPA_WPA2_PSK: return "WPA/WPA2-PSK campuran";
    case WIFI_AUTH_WPA2_ENTERPRISE: return "WPA2-Enterprise";
    case WIFI_AUTH_WPA3_PSK: return "WPA3-SAE";
    case WIFI_AUTH_WPA2_WPA3_PSK: return "WPA2/WPA3 campuran";
    default: return "tidak dikenal";
  }
}
static const char* wifiCipherName(int c) {
  switch (c) {
    case WIFI_CIPHER_TYPE_NONE: return "none";
    case WIFI_CIPHER_TYPE_WEP40: return "WEP40";
    case WIFI_CIPHER_TYPE_WEP104: return "WEP104";
    case WIFI_CIPHER_TYPE_TKIP: return "TKIP";
    case WIFI_CIPHER_TYPE_CCMP: return "CCMP/AES";
    case WIFI_CIPHER_TYPE_TKIP_CCMP: return "TKIP+CCMP";
    case WIFI_CIPHER_TYPE_GCMP: return "GCMP";
    case WIFI_CIPHER_TYPE_GCMP256: return "GCMP256";
    default: return "-";
  }
}
// Flag audit defensif satu AP (teks pendek, kosong bila bersih)
static String wifiAuditFlags(const WifiScanEntry& e) {
  String f;
  auto add = [&](const char* t) { if (!f.isEmpty()) f += " | "; f += t; };
  if (e.enc == WIFI_AUTH_OPEN) add("OPEN tanpa enkripsi");
  if (e.enc == WIFI_AUTH_WEP) add("WEP lemah");
  if (e.enc == WIFI_AUTH_WPA_PSK) add("WPA1 lemah");
  if (e.cipher == WIFI_CIPHER_TYPE_TKIP ||
      e.cipher == WIFI_CIPHER_TYPE_TKIP_CCMP) add("TKIP aktif");
  if (e.dupSsid) add("SSID kembar (BSSID beda)");
  if (e.chanCount >= 4) add("channel padat");
  if (e.hidden) add("SSID hidden");
  return f;
}
static bool wifiEntryFlagged(const WifiScanEntry& e) {
  return e.enc == WIFI_AUTH_OPEN || e.enc == WIFI_AUTH_WEP ||
         e.enc == WIFI_AUTH_WPA_PSK || e.dupSsid || e.chanCount >= 4 ||
         e.cipher == WIFI_CIPHER_TYPE_TKIP ||
         e.cipher == WIFI_CIPHER_TYPE_TKIP_CCMP;
}

static void renderWifiScan() {
  tft.fillScreen(TFT_BLACK);
  tft.setTextColor(TFT_CYAN, TFT_BLACK);
  tft.drawString("WiFi Scan", 8, 6, 4);
  tft.setTextColor(TFT_WHITE, TFT_BLACK);
  String hdr = wifiScanCount < 0 ? "scanning..." :
               String(wifiScanCount) + " AP";
  tft.drawRightString(hdr, 312, 10, 2);
  tft.drawFastHLine(0, 36, 320, TFT_DARKGREY);
  if (wifiScanListN == 0) {
    tft.setTextColor(TFT_YELLOW, TFT_BLACK);
    tft.drawString(wifiScanCount < 0 ? "Mencari jaringan..." : "Tidak ada AP",
                   8, 60, 4);
  } else {
    if (wifiSel >= wifiScanListN) wifiSel = wifiScanListN - 1;
    if (wifiSel < 0) wifiSel = 0;
    for (int i = 0; i < wifiScanListN; i++) {
      int y = 42 + i * 22;
      auto& e = wifiScanList[i];
      bool sel = (i == wifiSel);
      uint16_t rowBg = sel ? (uint16_t)0x2D7F : TFT_BLACK;
      if (sel) tft.fillRect(0, y - 2, 320, 22, rowBg);
      String ssid = e.hidden ? "(hidden)" : e.ssid;
      if (ssid.length() > 20) ssid = ssid.substring(0, 20);
      uint16_t c = e.rssi >= -55 ? TFT_GREEN :
                   e.rssi >= -70 ? TFT_YELLOW : TFT_ORANGE;
      tft.setTextColor(sel ? TFT_WHITE : c, rowBg);
      tft.drawString(String(sel ? ">" : " ") + String(i + 1) + ". " + ssid,
                     6, y, 2);
      if (wifiEntryFlagged(e)) {
        tft.setTextColor(TFT_RED, rowBg);
        tft.drawString("!", 196, y, 2);
      }
      tft.setTextColor(TFT_WHITE, rowBg);
      String meta = String(e.rssi) + "dBm ch" + String(e.channel) +
                    " " + wifiEncShort(e.enc);
      tft.drawRightString(meta, 312, y, 2);
    }
  }
  tft.setTextColor(TFT_DARKGREY, TFT_BLACK);
  tft.drawString("BOOT: tekan=pindah  tahan=detail  tap=detail", 8, 222, 1);
}

static void renderWifiDetail() {
  tft.fillScreen(TFT_BLACK);
  tft.fillRect(0, 0, 86, 34, (uint16_t)0x2D7F);
  tft.setTextColor(TFT_WHITE, (uint16_t)0x2D7F);
  tft.drawString("< Kembali", 8, 9, 2);
  tft.setTextColor(TFT_CYAN, TFT_BLACK);
  tft.drawString("Detail AP", 96, 6, 4);
  tft.drawFastHLine(0, 36, 320, TFT_DARKGREY);
  if (!wifiDetailValid) {
    tft.setTextColor(TFT_YELLOW, TFT_BLACK);
    tft.drawString("Tidak ada AP dipilih", 8, 60, 4);
    return;
  }
  const WifiScanEntry& e = wifiDetail;
  int y = 44;
  auto row = [&](const String& k, const String& v, uint16_t vc = TFT_WHITE) {
    tft.setTextColor(TFT_DARKGREY, TFT_BLACK);
    tft.drawString(k, 8, y, 2);
    tft.setTextColor(vc, TFT_BLACK);
    String vv = v;
    if (vv.length() > 30) vv = vv.substring(0, 30);
    tft.drawString(vv, 92, y, 2);
    y += 20;
  };
  row("SSID", e.hidden ? "(hidden)" : e.ssid);
  row("BSSID", e.bssid);
  row("Channel", String(e.channel) +
      (e.chanCount > 1 ? "  (" + String(e.chanCount) + " AP di channel ini)"
                       : ""));
  row("RSSI", String(e.rssi) + " dBm",
      e.rssi >= -55 ? TFT_GREEN : e.rssi >= -70 ? TFT_YELLOW : TFT_ORANGE);
  row("Enkripsi", wifiEncFull(e.enc));
  row("Cipher", wifiCipherName(e.cipher));
  row("Hidden", e.hidden ? "ya" : "tidak");
  y += 4;
  tft.setTextColor(TFT_CYAN, TFT_BLACK);
  tft.drawString("Audit:", 8, y, 2);
  y += 20;
  String flags = wifiAuditFlags(e);
  if (flags.isEmpty()) {
    tft.setTextColor(TFT_GREEN, TFT_BLACK);
    tft.drawString("Tidak ada flag kelemahan terdeteksi", 8, y, 2);
  } else {
    tft.setTextColor(TFT_RED, TFT_BLACK);
    // pecah flag per " | " jadi baris sendiri
    int start = 0;
    while (start < (int)flags.length() && y < 222) {
      int sep = flags.indexOf(" | ", start);
      String one = sep < 0 ? flags.substring(start)
                           : flags.substring(start, sep);
      tft.drawString("- " + one, 8, y, 2);
      y += 18;
      if (sep < 0) break;
      start = sep + 3;
    }
  }
  tft.setTextColor(TFT_DARKGREY, TFT_BLACK);
  tft.drawString("BOOT tekan / tap Kembali = balik ke daftar", 8, 222, 1);
}

static void wifiUiShow(WifiUiMode mode) {
  wifiUiMode = mode;
  wifiScanShowing = (mode != WIFI_UI_LAYOUT);
  wifiScreenToggle = millis();
  if (mode == WIFI_UI_SCAN) renderWifiScan();
  else if (mode == WIFI_UI_DETAIL) renderWifiDetail();
  else renderLayout();
}
static void wifiUiInteract() { wifiLastInteract = millis(); }
static void wifiUiNext() {
  wifiUiInteract();
  if (wifiUiMode == WIFI_UI_LAYOUT) { wifiUiShow(WIFI_UI_SCAN); return; }
  if (wifiUiMode == WIFI_UI_DETAIL) { wifiUiShow(WIFI_UI_SCAN); return; }
  if (wifiScanListN > 0) wifiSel = (wifiSel + 1) % wifiScanListN;
  renderWifiScan();
}
static void wifiUiOpenDetail(int idx) {
  wifiUiInteract();
  if (idx < 0 || idx >= wifiScanListN) return;
  wifiSel = idx;
  wifiDetail = wifiScanList[idx];
  wifiDetailValid = true;
  wifiUiShow(WIFI_UI_DETAIL);
  addLog("wifi detail " + wifiDetail.ssid + " " + wifiDetail.bssid);
}

// Tombol BOOT GPIO0: singkat=pindah/balik, lama >800ms=buka detail.
// GPIO0 strapping hanya saat boot; sesudah jalan aman jadi tombol.
static void bootButtonPoll() {
  static bool wasDown = false;
  static uint32_t downAt = 0;
  static bool longFired = false;
  bool down = digitalRead(0) == LOW;
  uint32_t now = millis();
  if (down && !wasDown) { downAt = now; longFired = false; }
  if (down && !longFired && now - downAt > 800) {
    longFired = true;
    wifiUiInteract();
    if (wifiUiMode == WIFI_UI_SCAN) wifiUiOpenDetail(wifiSel);
    else if (wifiUiMode == WIFI_UI_LAYOUT) wifiUiShow(WIFI_UI_SCAN);
    else wifiUiShow(WIFI_UI_SCAN);  // detail: tahan = balik juga
  }
  if (!down && wasDown && !longFired && now - downAt > 30) wifiUiNext();
  wasDown = down;
}

// Scan async tiap 15 dtk. Auto-rotate layout<->scan tiap 10 dtk hanya
// bila 30 dtk tanpa interaksi; layar detail tidak di-rotate.
static void wifiScanPoll() {
  uint32_t now = millis();
  bootButtonPoll();
  if (wifiScreenToggle == 0) wifiScreenToggle = now;
  if (wifiUiMode != WIFI_UI_DETAIL && now - wifiLastInteract > 30000 &&
      now - wifiScreenToggle > 10000) {
    wifiUiShow(wifiUiMode == WIFI_UI_SCAN ? WIFI_UI_LAYOUT : WIFI_UI_SCAN);
  }
  if (!wifiScanRunning && now - wifiScanLastStart > 15000) {
    wifiScanLastStart = now;
    int r = WiFi.scanNetworks(true);  // async, tidak blokir loop
    wifiScanRunning = (r == WIFI_SCAN_RUNNING);
    if (!wifiScanRunning)
      Serial.printf("WIFI_SCAN start gagal r=%d\n", r);
  }
  if (wifiScanRunning) {
    int n = WiFi.scanComplete();
    if (n >= 0) {
      wifiScanRunning = false;
      wifiScanCount = n;
      int m = min(n, 64);
      // cipher pairwise dari record mentah (flag TKIP), best-effort
      static wifi_ap_record_t recs[64];
      uint16_t recN = (uint16_t)m;
      bool haveRecs = esp_wifi_scan_get_ap_records(&recN, recs) == ESP_OK;
      // urut RSSI terkuat, ambil 8 teratas; flag dihitung dari semua AP
      int idx[64];
      for (int i = 0; i < m; i++) idx[i] = i;
      for (int i = 0; i < m; i++)
        for (int j = i + 1; j < m; j++)
          if (WiFi.RSSI(idx[j]) > WiFi.RSSI(idx[i])) {
            int t = idx[i]; idx[i] = idx[j]; idx[j] = t;
          }
      String prevBssid = (wifiSel >= 0 && wifiSel < wifiScanListN)
                             ? wifiScanList[wifiSel].bssid : String("");
      wifiScanListN = min(m, 8);
      for (int i = 0; i < wifiScanListN; i++) {
        int k = idx[i];
        WifiScanEntry& e = wifiScanList[i];
        e.ssid = WiFi.SSID(k);
        e.hidden = e.ssid.isEmpty();
        e.bssid = WiFi.BSSIDstr(k);
        e.rssi = WiFi.RSSI(k);
        e.channel = WiFi.channel(k);
        e.enc = (int)WiFi.encryptionType(k);
        e.cipher = WIFI_CIPHER_TYPE_UNKNOWN;
        if (haveRecs) {
          for (int r2 = 0; r2 < (int)recN; r2++) {
            char bs[18];
            snprintf(bs, sizeof(bs), "%02X:%02X:%02X:%02X:%02X:%02X",
                     recs[r2].bssid[0], recs[r2].bssid[1], recs[r2].bssid[2],
                     recs[r2].bssid[3], recs[r2].bssid[4], recs[r2].bssid[5]);
            if (e.bssid.equalsIgnoreCase(bs)) {
              e.cipher = (int)recs[r2].pairwise_cipher;
              break;
            }
          }
        }
        e.dupSsid = false;
        e.chanCount = 0;
        for (int j = 0; j < m; j++) {
          if (WiFi.channel(j) == e.channel) e.chanCount++;
          if (j != k && !e.hidden && WiFi.SSID(j) == e.ssid &&
              WiFi.BSSIDstr(j) != e.bssid)
            e.dupSsid = true;
        }
      }
      // pertahankan pilihan berdasarkan BSSID sebisa mungkin
      if (!prevBssid.isEmpty()) {
        for (int i = 0; i < wifiScanListN; i++)
          if (wifiScanList[i].bssid == prevBssid) { wifiSel = i; break; }
      }
      if (wifiSel >= wifiScanListN) wifiSel = max(0, wifiScanListN - 1);
      // segarkan snapshot detail bila AP yang sama masih terlihat
      if (wifiDetailValid) {
        for (int i = 0; i < wifiScanListN; i++)
          if (wifiScanList[i].bssid == wifiDetail.bssid) {
            wifiDetail = wifiScanList[i];
            break;
          }
      }
      Serial.printf("WIFI_SCAN n=%d top=%s %ddBm\n", n,
                    wifiScanListN ? wifiScanList[0].ssid.c_str() : "-",
                    wifiScanListN ? wifiScanList[0].rssi : 0);
      WiFi.scanDelete();
      if (wifiUiMode == WIFI_UI_SCAN) renderWifiScan();
      else if (wifiUiMode == WIFI_UI_DETAIL) renderWifiDetail();
    } else if (n == WIFI_SCAN_FAILED) {
      wifiScanRunning = false;
      Serial.println("WIFI_SCAN gagal");
    }
  }
}

static void lcdSetup() {
  pinMode(PIN_BL, OUTPUT);
  digitalWrite(PIN_BL, HIGH);
  tft.init();
  // Diagnostik: ID display via RDDID (0x04); 0x000000/0xFFFFFFFF = MISO
  // tidak menjawab (kabel SDO/CS/SCL atau modul belum ter-init).
  Serial.printf("LCD_ID=0x%08lX pins CS=%d DC=%d RST=%d MOSI=%d SCLK=%d "
                "MISO=%d BL=%d TOUCH_CS=%d\n",
                (unsigned long)tft.readcommand32(0x04), TFT_CS, TFT_DC,
                TFT_RST, TFT_MOSI, TFT_SCLK, TFT_MISO, PIN_BL, TOUCH_CS);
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
  registerSwitchPinsFromJson();
  pinMode(0, INPUT_PULLUP);  // tombol BOOT: navigasi UI WiFi
  wifiLastInteract = millis();
  wifiScanLastStart = millis() - 15000;  // scan pertama langsung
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
    registerSwitchPins(doc);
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

static void registerSwitchPins(JsonDocument& doc) {
  JsonArray screens = doc["screens"].as<JsonArray>();
  auto scan = [](JsonArray widgets) {
    for (JsonObject w : widgets) {
      if (String(w["type"] | "") != "switch") continue;
      int pin = w["action"]["pin"] | 4;
      if (!layoutGpioPinOk(pin)) continue;
      pinMode(pin, OUTPUT);
      trackGpio(pin, digitalRead(pin));
    }
  };
  if (!screens.isNull() && screens.size() > 0) {
    for (JsonObject sc : screens) scan(sc["widgets"].as<JsonArray>());
  } else {
    scan(doc["widgets"].as<JsonArray>());
  }
}

static void handleTouchTap(int lx, int ly) {
  addLog("touch " + String(lx) + "," + String(ly));
  wifiUiInteract();
  if (wifiUiMode == WIFI_UI_DETAIL) {
    if (lx < 90 && ly < 36) wifiUiShow(WIFI_UI_SCAN);  // area Kembali
    delay(300);
    return;
  }
  if (wifiUiMode == WIFI_UI_SCAN) {
    for (int i = 0; i < wifiScanListN; i++) {
      int y = 42 + i * 22;
      if (ly >= y - 2 && ly < y + 20) { wifiUiOpenDetail(i); break; }
    }
    delay(300);
    return;
  }
  JsonDocument doc;
  if (deserializeJson(doc, layoutJson)) return;
  for (JsonObject w : layoutCurrentWidgets(doc)) {
    String wtype = w["type"] | "";
    if (wtype != "button" && wtype != "switch") continue;
    int x = w["x"] | 0, y = w["y"] | 0, ww = w["w"] | 0, hh = w["h"] | 0;
    if (!(lx >= x && lx < x + ww && ly >= y && ly < y + hh)) continue;
    JsonObject a = w["action"].as<JsonObject>();
    String act = a["action"] | "";
    if (wtype == "switch" && act.isEmpty()) act = "gpio.toggle";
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
        trackGpio(pin, v);
        addLog("gpio " + String(pin) + " -> " + String(v));
        renderLayout();  // switch pill langsung berubah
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
static DHT* dht = nullptr;
static OneWire* oneWire = nullptr;
static DallasTemperature* dallas = nullptr;
static Adafruit_BME280 bme;
static bool bmeOk = false;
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
  String j = "{\"panel\":\"" + jsonEscape(cfgName) + "\",\"board_name\":\"" + jsonEscape(cfgName) + "\",\"status\":\"" + state + "\"";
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
  mqttLastMs = millis(); mqttLastOk = ok; mqttLastTopic = mqttTopic;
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
  mqttLastMs = millis(); mqttLastOk = ok; mqttLastTopic = topic;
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
static bool gpioAllowedFwd(int pin) { return gpioAllowed(pin); }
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
    trackGpio(pin, val);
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
                      "\"mac\":\"%s\",\"status\":\"%s\",\"ip\":\"%s\","
                      "\"mdns\":\"espscope.local\",\"panel\":\"%s\","
                      "\"board_name\":\"%s\"}\n",
                      (unsigned)(ESP.getFlashChipSize() / 1048576),
                      psramFound() ? "true" : "false",
                      WiFi.macAddress().c_str(), state.c_str(),
                      (WiFi.status() == WL_CONNECTED ? WiFi.localIP()
                                                     : WiFi.softAPIP())
                          .toString().c_str(),
                      cfgName.c_str(), cfgName.c_str());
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
      } else if (line.startsWith("TELEGRAM\t")) {
        int t1 = line.indexOf('\t', 9);
        String token = t1 > 0 ? line.substring(9, t1) : "";
        String chat = t1 > 0 ? line.substring(t1 + 1) : "";
        token.trim(); chat.trim();
        if (token.isEmpty() || chat.isEmpty()) {
          Serial.println("ERR TELEGRAM format: TELEGRAM<tab>token<tab>chat_id");
        } else {
          cfgTgToken = token; cfgTgChat = chat;
          prefs.putString("tg_token", cfgTgToken);
          prefs.putString("tg_chat", cfgTgChat);
          Serial.println("TELEGRAM_SAVED chat " + tgChatMasked());
        }
      } else if (line.startsWith("TGALL\t")) {
        // TGALL<tab>token<tab>chat<tab>tpl_status<tab>tpl_test<tab>tpl_gpio<tab>tpl_sensor<tab>gpio_pin<tab>bind<tab>op<tab>val
        String f[11]; int idx = 0, start = 0;
        for (int i = 0; i <= (int)line.length() && idx < 11; i++) {
          if (i == (int)line.length() || line[i] == '\t') {
            f[idx++] = line.substring(start, i); start = i + 1;
          }
        }
        if (!f[1].isEmpty()) cfgTgToken = f[1];
        if (!f[2].isEmpty()) cfgTgChat = f[2];
        tgTplStatus = tgUnescapeTpl(f[3]); tgTplTest = tgUnescapeTpl(f[4]);
        tgTplGpio = tgUnescapeTpl(f[5]); tgTplSensor = tgUnescapeTpl(f[6]);
        tgGpioPin = f[7].toInt();
        if (!f[8].isEmpty()) tgSensorBind = f[8];
        if (!f[9].isEmpty()) tgSensorOp = f[9];
        tgSensorVal = f[10].toFloat();
        tgSaveAll();
        Serial.println("TELEGRAM_SAVED chat " + tgChatMasked());
      } else if (line.startsWith("WXCFG\t")) {
        // WXCFG<tab>lat<tab>lon<tab>city
        int t1 = line.indexOf('\t', 6);
        int t2 = t1 < 0 ? -1 : line.indexOf('\t', t1 + 1);
        if (t1 < 0 || t2 < 0) {
          Serial.println("ERR WXCFG format: WXCFG<tab>lat<tab>lon<tab>city");
        } else {
          wxLat = line.substring(6, t1).toFloat();
          wxLon = line.substring(t1 + 1, t2).toFloat();
          String city = line.substring(t2 + 1); city.trim();
          if (!city.isEmpty()) wxCity = city;
          wxSaveConfig();
          Serial.println("OK WXCFG " + wxCity + " " + String(wxLat, 4) + "," + String(wxLon, 4));
        }
      } else if (line == "WXSTATUS") {
        Serial.println("WXSTATUS " + weatherJson() + " " + airJson() + " " + cryptoJson());
      } else if (line == "TGTEST") {
        String err;
        if (telegramSend(telegramTestText(), &err)) Serial.println("TGTEST_OK");
        else Serial.println("TGTEST_FAIL " + err);
      } else if (line == "TGSTATUS") {
        Serial.println(String("TGSTATUS configured=") + (telegramConfigured() ? "yes" : "no") +
                       " chat=" + tgChatMasked());
      } else if (line.startsWith("BOARDNAME\t") || line == "BOARDNAME") {
        // BOARDNAME<tab>nama board (maks 32)
        String err;
        String nm = line.length() > 10 ? line.substring(10) : "";
        if (setBoardName(nm, &err)) Serial.println("OK BOARDNAME " + cfgName);
        else Serial.println("ERR BOARDNAME " + err);
      } else if (line == "STATUS") {
        Serial.println("STATUS " + jsonStatus());
      } else {
        Serial.println(line.startsWith("TELEGRAM") || line.startsWith("TGALL") ? "ERR format Telegram salah" : "ERR perintah tidak dikenal: " + line);
      }
      line = "";
    } else if (line.length() < 2048) {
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
  cfgTgToken = prefs.getString("tg_token", "");
  cfgTgChat = prefs.getString("tg_chat", "");
  tgTplStatus = prefs.getString("tg_tpl_status", "");
  tgTplTest = prefs.getString("tg_tpl_test", "");
  tgTplGpio = prefs.getString("tg_tpl_gpio", "");
  tgTplSensor = prefs.getString("tg_tpl_sensor", "");
  tgGpioPin = prefs.getInt("tg_gpio_pin", -1);
  tgSensorBind = prefs.getString("tg_sensor_bind", "temp");
  tgSensorOp = prefs.getString("tg_sensor_op", ">");
  tgSensorVal = prefs.getFloat("tg_sensor_val", 30.0f);
  mqttBroker = prefs.getString("mqtt_broker", "");
  mqttPort = prefs.getInt("mqtt_port", 1883);
  mqttTopic = prefs.getString("mqtt_topic", "espscope/telemetry");
  wxLat = prefs.getFloat("wx_lat", -7.2575f);
  wxLon = prefs.getFloat("wx_lon", 112.7521f);
  wxCity = prefs.getString("wx_city", "Surabaya");

  configTime(7 * 3600, 0, "pool.ntp.org");  // WIB, untuk bind time.*
  WiFi.mode(WIFI_AP_STA);
  WiFi.softAP(AP_SSID);
  if (!cfgSsid.isEmpty()) WiFi.begin(cfgSsid.c_str(), cfgPass.c_str());
  addLog("AP " + String(AP_SSID) + " di " + WiFi.softAPIP().toString());
  startMdns(cfgName, state);  // AP mode; di-refresh saat STA konek (loop)

  server.on("/", []() { server.send_P(200, "text/html", PAGE); });
  server.on("/display", []() { server.send_P(200, "text/html", DISPLAY_PAGE); });
  server.on("/api/status", []() { server.send(200, "application/json", jsonStatus()); });
  server.on("/api/log", []() { server.send(200, "text/plain", logBuf); });
  server.on("/api/gpio", []() {
    int pin = server.arg("pin").toInt();
    String out;
    if (server.arg("mode") == "toggle") {
      if (!gpioAllowed(pin)) out = "ERR pin " + String(pin) + " cadangan/tidak aman";
      else {
        int v = digitalRead(pin) ? 0 : 1;
        pinMode(pin, OUTPUT);
        digitalWrite(pin, v ? HIGH : LOW);
        trackGpio(pin, v);
        out = "OK TOGGLE " + String(pin) + " " + String(v);
      }
    }
    else if (server.hasArg("pwm")) out = gpioCmd("PWM", pin, "", server.arg("pwm").toInt());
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
    if (server.hasArg("publish")) {
      if (server.hasArg("ptopic")) {
        String payload = server.arg("ppayload");
        if (payload.length() > 120) payload = payload.substring(0, 120);
        server.send(200, "text/plain", mqttPublishTo(server.arg("ptopic"), payload));
      } else server.send(200, "text/plain", mqttPublish());
      return;
    }
    server.send(200, "application/json",
      "{\"broker\":\"" + mqttBroker + "\",\"port\":" + String(mqttPort) +
      ",\"topic\":\"" + mqttTopic + "\",\"payload\":" + mqttPayload() + "}");
  });
  server.on("/api/telegram", HTTP_GET, []() {
    server.send(200, "application/json",
      String("{\"configured\":") + (telegramConfigured() ? "true" : "false") +
      ",\"chat_id_masked\":\"" + tgChatMasked() +
      "\",\"tpl_status\":\"" + jsonEscape(tgTplOr(tgTplStatus, "status")) +
      "\",\"tpl_test\":\"" + jsonEscape(tgTplOr(tgTplTest, "test")) +
      "\",\"tpl_gpio\":\"" + jsonEscape(tgTplOr(tgTplGpio, "gpio")) +
      "\",\"tpl_sensor\":\"" + jsonEscape(tgTplOr(tgTplSensor, "sensor")) +
      "\",\"gpio_pin\":" + String(tgGpioPin) +
      ",\"sensor_bind\":\"" + tgSensorBind +
      "\",\"sensor_op\":\"" + tgSensorOp +
      "\",\"sensor_val\":" + String(tgSensorVal, 1) + "}");
  });
  server.on("/api/telegram", HTTP_POST, []() {
    String token = server.arg("token"), chat = server.arg("chat_id");
    token.trim(); chat.trim();
    if (!token.isEmpty()) cfgTgToken = token;
    if (!chat.isEmpty()) cfgTgChat = chat;
    if (server.hasArg("tpl_status")) tgTplStatus = server.arg("tpl_status");
    if (server.hasArg("tpl_test")) tgTplTest = server.arg("tpl_test");
    if (server.hasArg("tpl_gpio")) tgTplGpio = server.arg("tpl_gpio");
    if (server.hasArg("tpl_sensor")) tgTplSensor = server.arg("tpl_sensor");
    if (server.hasArg("gpio_pin")) tgGpioPin = server.arg("gpio_pin").toInt();
    if (server.hasArg("sensor_bind")) tgSensorBind = server.arg("sensor_bind");
    if (server.hasArg("sensor_op")) tgSensorOp = server.arg("sensor_op");
    if (server.hasArg("sensor_val")) tgSensorVal = server.arg("sensor_val").toFloat();
    tgSaveAll();
    server.send(200, "application/json",
      String("{\"ok\":true,\"configured\":") + (telegramConfigured() ? "true" : "false") +
      ",\"chat_id_masked\":\"" + tgChatMasked() + "\"}");
  });
  server.on("/api/telegram/test", HTTP_POST, []() {
    String err;
    bool ok = telegramSend(telegramTestText(), &err);
    server.send(ok ? 200 : 502, "application/json",
      String("{\"ok\":") + (ok ? "true" : "false") +
      ",\"error\":\"" + jsonEscape(err) + "\"}");
  });
  server.on("/api/weather", HTTP_GET, []() {
    server.send(200, "application/json",
      "{\"weather\":" + weatherJson() + ",\"air\":" + airJson() +
      ",\"crypto\":" + cryptoJson() + "}");
  });
  server.on("/api/weather/config", HTTP_POST, []() {
    if (server.hasArg("lat")) wxLat = server.arg("lat").toFloat();
    if (server.hasArg("lon")) wxLon = server.arg("lon").toFloat();
    if (server.hasArg("city") && !server.arg("city").isEmpty())
      wxCity = server.arg("city");
    wxSaveConfig();
    server.send(200, "application/json",
      "{\"ok\":true,\"weather\":" + weatherJson() + "}");
  });
  server.on("/api/board/name", HTTP_GET, []() {
    server.send(200, "application/json",
      "{\"ok\":true,\"name\":\"" + jsonEscape(cfgName) +
      "\",\"panel\":\"" + jsonEscape(cfgName) + "\"}");
  });
  server.on("/api/board/name", HTTP_POST, []() {
    String err;
    if (!setBoardName(server.arg("name"), &err)) {
      server.send(400, "application/json",
        "{\"ok\":false,\"error\":\"" + jsonEscape(err) + "\"}");
      return;
    }
    startMdns(cfgName, state);  // refresh TXT panel
    server.send(200, "application/json",
      "{\"ok\":true,\"name\":\"" + jsonEscape(cfgName) +
      "\",\"panel\":\"" + jsonEscape(cfgName) + "\"}");
  });
  server.on("/config", []() { server.send(200, "text/html", configPage()); });
  server.on("/save", HTTP_POST, []() {
    setBoardName(server.arg("name"));  // invalid/kosong = nama lama tetap
    prefs.putString("ssid", server.arg("ssid"));
    if (!server.arg("pass").isEmpty()) prefs.putString("pass", server.arg("pass"));
    prefs.putString("hook", server.arg("hook"));
    if (!server.arg("tg_token").isEmpty()) prefs.putString("tg_token", server.arg("tg_token"));
    prefs.putString("tg_chat", server.arg("tg_chat"));
    server.send(200, "text/html", "Tersimpan, restart... <a href=/>kembali</a>");
    delay(500);
    ESP.restart();
  });
  updater.setup(&server, "/update");
#ifdef WITH_LCD
  lcdRoutes();
#else
  layoutRoutesLite();
#endif
  server.begin();
#ifdef WITH_LCD
  lcdSetup();
#endif
  addLog("web server jalan");
}

void loop() {
  server.handleClient();
  extPoll();  // cuaca/udara/crypto berkala (satu fetch per putaran)
  startMdns(cfgName, state);  // no-op bila IP tidak berubah; jalan saat STA dapat IP
  serialProvisionPoll();
#ifdef WITH_LCD
  static uint32_t lastLcd = 0;
  if (millis() - lastLcd > 2000) { lastLcd = millis(); renderLayout(); }
  wifiScanPoll();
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
    if (!prevState.isEmpty()) { sendWebhook(state); telegramAlertStatus(prevState, state); }
#ifdef WITH_LCD
    renderLayout();
#endif
    prevState = state;
    stateSince = millis();
  }
  telegramEventsPoll();
}
