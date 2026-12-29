//! Konfigurasi, riwayat chat, daftar perangkat & event real-time (SSE) ke jendela.
//! Format config.json / history.json sama dengan versi Python, jadi upgrade tetap membawa data lama.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{env, APP, VERSION};

pub const PEER_TIMEOUT: f64 = 12.0;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub id: String,
    pub name: String,
    pub key: String,
    pub save_dir: String,
    pub open_on_receive: bool,
    pub lang: String,
    pub manual: Vec<String>,
    pub known: BTreeMap<String, String>,
    /// Nama panggilan lokal untuk perangkat lain (id -> alias), hanya tampil di laptop ini.
    pub aliases: BTreeMap<String, String>,
    /// Token untuk HP lewat browser (isi QR code). Diganti = semua HP terputus.
    pub phone_token: String,
    /// Perangkat yang diblokir (id -> nama saat diblokir): kirimannya ditolak.
    pub blocked: BTreeMap<String, String>,
    /// "Tanya dulu": perangkat baru harus diizinkan sebelum boleh mengirim.
    pub ask_new: bool,
    /// Perangkat yang sudah diizinkan (tidak ditanya lagi).
    pub trusted: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>, // field lain dari versi lain tetap disimpan
}

impl Default for Config {
    fn default() -> Self {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
        Config {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: device_model().unwrap_or_else(hostname),
            key: String::new(),
            save_dir: Path::new(&home).join("Downloads").join(APP).to_string_lossy().into_owned(),
            open_on_receive: true,
            lang: "en".into(),
            manual: vec![],
            known: BTreeMap::new(),
            aliases: BTreeMap::new(),
            phone_token: String::new(),
            blocked: BTreeMap::new(),
            ask_new: false,
            trusted: vec![],
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// Nama komputer Windows (kosong untuk versi lama yang belum mengirimnya).
    pub host: String,
    pub ip: String,
    pub port: u16,
    pub seen: f64,
    pub manual: bool,
    /// Mendukung kanal terenkripsi (2.3+). Versi lama dilayani tanpa enkripsi.
    pub enc: bool,
}

pub struct Inner {
    pub cfg: Config,
    pub history: Vec<Value>,
    pub peers: BTreeMap<String, Peer>,
}

pub struct State {
    inner: Mutex<Inner>,
    subs: Mutex<Vec<Sender<String>>>,
    dirty: AtomicBool,
    pub about_shown: AtomicBool,
}

static STATE: OnceLock<State> = OnceLock::new();

pub fn st() -> &'static State {
    STATE.get().expect("state")
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn now_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn sha_hex(s: &str) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, s.as_bytes()).as_ref())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Bahasa aktif; sebelum state siap (installer), baca dari config.json.
pub fn current_lang() -> String {
    if let Some(s) = STATE.get() {
        return s.lock().cfg.lang.clone();
    }
    fs::read_to_string(env().data_dir.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("lang").and_then(|l| l.as_str()).map(String::from))
        .filter(|l| crate::i18n::LANGS.contains(&l.as_str()))
        .unwrap_or_else(|| "en".into())
}

fn load<T: serde::de::DeserializeOwned>(p: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(p).ok()?).ok()
}

fn dump(p: &Path, v: &impl Serialize) {
    let tmp = p.with_extension("json.tmp");
    if let Ok(s) = serde_json::to_string(v) {
        if fs::write(&tmp, s).is_ok() {
            let _ = fs::rename(&tmp, p);
        }
    }
}

pub fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

/// Nama model laptop dari BIOS, mis. "Asus ROG GL503VM", "Lenovo ThinkPad T480", "HP Pavilion 14".
pub fn device_model() -> Option<String> {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS").ok()?;
    let get = |n: &str| -> String {
        let v: String = k.get_value(n).unwrap_or_default();
        let v = v.trim().to_string();
        let l = v.to_lowercase();
        let junk = ["o.e.m", "oem", "default string", "system product", "system manufacturer", "system version",
                    "not applicable", "not specified", "to be filled", "none", "undefined", "type1", "chassis"];
        if l.is_empty() || l.len() < 2 || junk.iter().any(|j| l.contains(j))
            || l.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ' ') {
            String::new()
        } else {
            v
        }
    };
    let manu = get("SystemManufacturer");
    let family = get("SystemFamily");
    let product = get("SystemProductName");
    let version = get("SystemVersion");
    let ml = manu.to_lowercase();
    let brand = if ml.contains("asus") { "Asus".to_string() }
        else if ml.contains("hewlett") || ml == "hp" || ml.starts_with("hp ") { "HP".into() }
        else if ml.contains("dell") { "Dell".into() }
        else if ml.contains("lenovo") { "Lenovo".into() }
        else if ml.contains("acer") { "Acer".into() }
        else if ml.contains("micro-star") || ml.contains("msi") { "MSI".into() }
        else if ml.contains("microsoft") { "Microsoft".into() }
        else if ml.contains("samsung") { "Samsung".into() }
        else if ml.contains("toshiba") || ml.contains("dynabook") { "Dynabook".into() }
        else if ml.contains("gigabyte") { "Gigabyte".into() }
        else if ml.contains("huawei") { "Huawei".into() }
        else if ml.contains("apple") { "Apple".into() }
        else {
            manu.split_whitespace().next().unwrap_or("").trim_end_matches([',', '.']).to_string()
        };
    // Lenovo menaruh nama dagang di SystemVersion; SystemProductName hanya kode tipe mesin.
    let mut model = if brand == "Lenovo" && !version.is_empty() { version.clone() } else { product.clone() };
    if model.is_empty() {
        return None;
    }
    let low = model.to_lowercase();
    let fl = family.to_lowercase();
    if !family.is_empty() && family.len() <= 20 && !family.contains('_') && !low.contains(&fl)
        && fl != brand.to_lowercase() && !fl.contains(&low) {
        model = format!("{family} {model}");
    }
    let full = if brand.is_empty() || model.to_lowercase().starts_with(&brand.to_lowercase()) {
        model
    } else {
        format!("{brand} {model}")
    };
    Some(full.chars().take(60).collect())
}

/// Hapus sisa transfer masuk yang gagal dan tidak dilanjutkan > 3 hari.
/// Hanya .part milik pesan LanDrop sendiri, bukan sembarang .part di folder.
fn clean_stale_parts(history: &[Value]) {
    for m in history {
        if m["dir"] != "in" || m["status"] != "failed" {
            continue;
        }
        let Some(p) = m["path"].as_str() else { continue };
        let part = PathBuf::from(format!("{p}.part"));
        let old = fs::metadata(&part).ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|e| e > Duration::from_secs(3 * 86400));
        if old {
            let _ = fs::remove_file(part);
        }
    }
}

impl State {
    pub fn init() {
        let d = &env().data_dir;
        let _ = fs::create_dir_all(d);
        let mut cfg: Config = load(&d.join("config.json")).unwrap_or_default();
        if cfg.phone_token.is_empty() {
            cfg.phone_token = crate::phone::new_token();
        }
        // Nama lama = nama komputer bawaan (belum pernah diganti) -> pakai nama model laptop.
        if cfg.name.eq_ignore_ascii_case(&hostname()) {
            if let Some(m) = device_model() {
                cfg.name = m;
            }
        }
        let mut history: Vec<Value> = load(&d.join("history.json")).unwrap_or_default();
        let mut rescued = false;
        for m in history.iter_mut() {
            let status = m["status"].as_str().unwrap_or("").to_string();
            if matches!(status.as_str(), "waiting" | "sending" | "receiving") {
                m["status"] = json!("failed");
            }
            rescued |= crate::transfer::rescue_unpack(m);
        }
        clean_stale_parts(&history);
        let s = State {
            inner: Mutex::new(Inner { cfg, history, peers: BTreeMap::new() }),
            subs: Mutex::new(vec![]),
            dirty: AtomicBool::new(rescued),
            about_shown: AtomicBool::new(false),
        };
        let _ = STATE.set(s);
        st().save_cfg();
        let mut ticks: u64 = 0;
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let s = st();
            ticks += 1;
            if ticks % (6 * 3600) == 0 {
                // LanDrop bisa berhari-hari di tray: cek ulang sisa .part tiap 6 jam
                let failed: Vec<Value> = s.lock().history.iter()
                    .filter(|m| m["dir"] == "in" && m["status"] == "failed").cloned().collect();
                clean_stale_parts(&failed);
            }
            s.save_history();
        });
    }

    /// Simpan riwayat jika ada yang berubah (tiap detik, dan sekali lagi sebelum LanDrop keluar).
    pub fn save_history(&self) {
        static SAVING: Mutex<()> = Mutex::new(());
        let _g = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        if self.dirty.swap(false, Ordering::SeqCst) {
            let data: Vec<Value> = {
                let g = self.lock();
                let n = g.history.len();
                g.history[n.saturating_sub(5000)..].to_vec()
            };
            dump(&env().data_dir.join("history.json"), &data);
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cfg(&self) -> Config {
        self.lock().cfg.clone()
    }

    pub fn save_cfg(&self) {
        let c = self.cfg();
        dump(&env().data_dir.join("config.json"), &c);
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    // auth: hash dari "kunci pasangan" yang sama di semua laptop
    pub fn key_tag(&self) -> String {
        sha_hex(&format!("tag:{}", self.lock().cfg.key))[..12].to_string()
    }

    pub fn auth(&self) -> String {
        sha_hex(&format!("auth:{}", self.lock().cfg.key))
    }

    pub fn has_subscribers(&self) -> bool {
        !self.subs.lock().unwrap().is_empty()
    }

    pub fn subscribe(&self, tx: Sender<String>) {
        self.subs.lock().unwrap().push(tx);
    }

    pub fn emit(&self, event: &str, data: Value) {
        let msg = format!("event: {event}\ndata: {data}\n\n");
        self.subs.lock().unwrap().retain(|tx| tx.send(msg.clone()).is_ok());
        crate::phone::on_event(event, &data);
        if event == "peers" || event == "settings" {
            crate::tray::update_tip();
        }
    }

    pub fn me(&self) -> Value {
        let c = self.cfg();
        json!({"id": c.id, "name": c.name, "host": hostname(), "model": device_model(), "port": env().http_port, "ips": crate::net::local_ips(),
               "version": VERSION, "tray": crate::tray::is_ok()})
    }

    pub fn public_peers(&self) -> Vec<Peer> {
        self.lock().peers.values().cloned().collect()
    }

    pub fn peer(&self, id: &str) -> Option<Peer> {
        self.lock().peers.get(id).cloned()
    }

    pub fn known(&self) -> Value {
        json!(self.lock().cfg.known)
    }

    pub fn peers_event(&self) -> Value {
        json!({"peers": self.public_peers(), "known": self.known(), "aliases": self.lock().cfg.aliases,
               "phones": crate::phone::online(), "blocked": self.lock().cfg.blocked.clone()})
    }

    /// Nama yang ditampilkan: alias lokal, lalu nama yang dikirim perangkat itu.
    pub fn label(&self, id: &str) -> String {
        let g = self.lock();
        g.cfg.aliases.get(id).cloned()
            .or_else(|| g.peers.get(id).map(|p| p.name.clone()))
            .or_else(|| g.cfg.known.get(id).cloned())
            .unwrap_or_else(|| "LanDrop".into())
    }

    pub fn set_alias(&self, id: &str, alias: &str) {
        {
            let mut g = self.lock();
            let a: String = alias.trim().chars().take(60).collect();
            if a.is_empty() {
                g.cfg.aliases.remove(id);
            } else {
                g.cfg.aliases.insert(id.into(), a);
            }
        }
        self.save_cfg();
        self.emit("peers", self.peers_event());
    }

    pub fn settings(&self) -> Value {
        let c = self.cfg();
        json!({"name": c.name, "key": c.key, "save_dir": c.save_dir, "open_on_receive": c.open_on_receive, "ask_new": c.ask_new,
               "manual": c.manual, "lang": c.lang, "autostart": crate::install::get_autostart(),
               "installed": crate::install::is_installed_copy(), "frozen": true})
    }

    pub fn settings_event(&self) -> Value {
        json!({"settings": self.settings(), "me": self.me()})
    }

    pub fn touch_peer(&self, id: &str, name: &str, host: &str, ip: &str, port: u16, manual: bool, enc: Option<bool>) -> bool {
        if crate::guard::is_blocked(id) {
            return false;
        }
        let (changed, save) = {
            let mut g = self.lock();
            let old = g.peers.get(id).cloned();
            let changed = match &old {
                None => true,
                Some(p) => p.name != name || p.host != host || p.ip != ip || p.port != port
                    || enc.is_some_and(|e| e && !p.enc),
            };
            // sekali terlihat mendukung enkripsi, tetap dipakai (tidak bisa diturunkan paket palsu)
            let enc = enc.unwrap_or(false) || old.as_ref().is_some_and(|p| p.enc);
            if old.is_none() {
                crate::log!("peer online: {name} ({host}) {ip}:{port} enc={enc}");
            }
            let manual = manual || old.map(|p| p.manual).unwrap_or(false);
            g.peers.insert(id.into(), Peer { id: id.into(), name: name.into(), host: host.into(), ip: ip.into(), port,
                                             seen: now_s(), manual, enc });
            let save = g.cfg.known.get(id).map(|n| n != name).unwrap_or(true);
            if save {
                g.cfg.known.insert(id.into(), name.into());
            }
            (changed, save)
        };
        if save {
            self.save_cfg();
        }
        if changed {
            self.emit("peers", self.peers_event());
        }
        changed
    }

    pub fn expire_peers(&self) {
        let cut = now_s() - PEER_TIMEOUT;
        let gone = {
            let mut g = self.lock();
            let before = g.peers.len();
            g.peers.retain(|_, p| {
                let keep = p.seen >= cut;
                if !keep {
                    crate::log!("peer offline (no signal for {PEER_TIMEOUT}s): {} {}:{}", p.name, p.ip, p.port);
                }
                keep
            });
            before != g.peers.len()
        };
        if gone {
            self.emit("peers", self.peers_event());
        }
    }

    pub fn add_msg(&self, m: Value) -> Value {
        self.lock().history.push(m.clone());
        self.mark_dirty();
        self.emit("msg", m.clone());
        m
    }

    /// Ubah pesan berdasarkan id lalu kirim versi barunya ke jendela.
    pub fn update_msg(&self, id: &str, f: impl FnOnce(&mut Map<String, Value>)) -> Option<Value> {
        let out = {
            let mut g = self.lock();
            let m = g.history.iter_mut().rev().find(|m| m["id"] == id)?;
            if let Some(o) = m.as_object_mut() {
                f(o);
            }
            m.clone()
        };
        self.mark_dirty();
        self.emit("msg", out.clone());
        Some(out)
    }

    pub fn set_status(&self, id: &str, status: &str, error: Option<String>) {
        self.update_msg(id, |m| {
            if m.get("status").is_some_and(|s| s == "cancelled") {
                return; // batal itu final
            }
            m.insert("status".into(), json!(status));
            m.insert("error".into(), error.map(Value::from).unwrap_or(Value::Null));
        });
    }

    /// Ganti status transfer yang masih berjalan; yang sudah dibatalkan/selesai tidak disentuh.
    pub fn update_active(&self, id: &str, status: &str) -> Option<Value> {
        let mut was = Value::Null;
        self.update_msg(id, |m| {
            let old = m.get("status").and_then(Value::as_str).unwrap_or("").to_string();
            if matches!(old.as_str(), "waiting" | "sending" | "receiving") {
                m.insert("status".into(), json!(status));
                was = json!(old);
            }
        })?;
        (!was.is_null()).then_some(was)
    }

    /// Ada kiriman yang masih menunggu atau berjalan?
    pub fn busy(&self) -> bool {
        self.lock().history.iter().any(|m| matches!(m["status"].as_str(), Some("waiting" | "sending" | "receiving")))
    }

    pub fn find_msg(&self, id: &str) -> Option<Value> {
        self.lock().history.iter().rev().find(|m| m["id"] == id).cloned()
    }

    pub fn history_tail(&self, n: usize) -> Vec<Value> {
        let g = self.lock();
        g.history[g.history.len().saturating_sub(n)..].to_vec()
    }

    pub fn clear_history(&self, peer: &str) {
        // transfer yang masih berjalan/menunggu tetap tampil supaya bisa dibatalkan
        self.lock().history.retain(|m| m["peer"] != peer
            || matches!(m["status"].as_str(), Some("waiting" | "sending" | "receiving")));
        self.mark_dirty();
        self.emit("cleared", json!({"peer": peer}));
    }
}
