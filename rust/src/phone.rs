//! HP lewat browser: laptop menampilkan QR berisi link ber-token. HP membuka /m dan bisa
//! chat & kirim/terima file dengan laptop ini, tanpa install aplikasi.
//!
//! Keamanan: token (dari QR) disimpan di cookie HttpOnly + SameSite=Lax: ikut saat link dibuka
//! dari aplikasi kamera/scanner, tapi tidak ikut pada POST/fetch dari website lain.
//! Bukan Strict: link dari aplikasi lain dianggap lintas situs, cookie Strict tidak terkirim. "Link baru" di laptop mengganti token dan memutus semua HP.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::i18n::t0;
use crate::net::{Request, CHUNK};
use crate::state::{new_id, now_ms, st};
use crate::transfer;

const M_HTML: &str = include_str!("../../m.html");
const PREFIX: &str = "ph_";
const COOKIE_AGE: u64 = 400 * 86400;

/// HP yang sedang membuka halaman: id -> jumlah koneksi.
static ONLINE: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
/// Aliran event (SSE) per HP.
static SUBS: Mutex<Vec<(String, Sender<String>)>> = Mutex::new(Vec::new());

pub fn is_phone(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub fn new_token() -> String {
    new_id()
}

/// HP yang sedang terhubung, untuk daftar perangkat di laptop.
pub fn online() -> Vec<String> {
    ONLINE.lock().unwrap().keys().cloned().collect()
}

fn token() -> String {
    st().cfg().phone_token
}

fn cookie(req: &Request, name: &str) -> String {
    req.header("Cookie").split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
        .unwrap_or_default()
}

fn valid_pid(p: &str) -> bool {
    is_phone(p) && p.len() <= 40 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Id HP jika cookie token masih berlaku.
fn authed(req: &Request) -> Option<String> {
    let tok = token();
    if tok.is_empty() || cookie(req, "ldt") != tok {
        return None;
    }
    Some(cookie(req, "ldp")).filter(|p| valid_pid(p))
}

/// Pesan untuk HP: tanpa path di laptop.
fn public_msg(m: &Value) -> Value {
    let mut m = m.clone();
    if let Some(o) = m.as_object_mut() {
        o.remove("path");
        o.remove("targets");
        if o.remove("folder").is_some() {
            // HP mengunduh folder sebagai ZIP
            let name = format!("{}.zip", o["name"].as_str().unwrap_or("folder"));
            o.insert("name".into(), json!(name));
            o.insert("mime".into(), json!("application/zip"));
        }
    }
    m
}

/// Setelah token diganti: bangunkan semua aliran HP agar langsung diputus.
/// Putus aliran HP tertentu (diblokir).
pub fn kick(pid: &str) {
    for (p, tx) in SUBS.lock().unwrap().iter() {
        if p == pid {
            let _ = tx.send(": kick\n\n".into());
        }
    }
}

pub fn kick_all() {
    SUBS.lock().unwrap().retain(|(_, tx)| tx.send(": kick\n\n".into()).is_ok());
}

/// Dipanggil dari State::emit: teruskan event yang menyangkut HP tersebut.
pub fn on_event(event: &str, data: &Value) {
    let mut subs = SUBS.lock().unwrap();
    if subs.is_empty() || !matches!(event, "msg" | "progress" | "cleared") {
        return;
    }
    let peer = match event {
        "progress" => st().find_msg(data["id"].as_str().unwrap_or("")).map(|m| m["peer"].as_str().unwrap_or("").to_string()),
        _ => data["peer"].as_str().map(String::from),
    };
    let Some(peer) = peer.filter(|p| is_phone(p)) else { return };
    let data = if event == "msg" { public_msg(data) } else { data.clone() };
    let line = format!("event: {event}\ndata: {data}\n\n");
    subs.retain(|(pid, tx)| *pid != peer || tx.send(line.clone()).is_ok());
}

pub fn handle(req: &mut Request) {
    let path = req.path.clone();
    if path == "/m" || path == "/m/" {
        if let Some(t) = req.query.get("t").cloned() {
            return link(req, &t);
        }
        // Halaman tidak berisi rahasia; HP tanpa cookie berlaku melihat "link tidak berlaku" dari API.
        return req.send_bytes(200, "text/html; charset=utf-8", M_HTML.as_bytes(), "Cache-Control: no-store\r\n");
    }
    if path == "/m/icon.ico" {
        return req.send_bytes(200, "image/x-icon", crate::api::ICON, "Cache-Control: max-age=3600\r\n");
    }
    let Some(pid) = authed(req) else {
        return req.send_json_code(401, &json!({"error": "relink"}));
    };
    if crate::guard::is_blocked(&pid) && path != "/m/api/state" {
        return req.fail(403, &crate::i18n::t0("blocked"));
    }
    match (req.method.as_str(), path.as_str()) {
        ("GET", "/m/api/state") => {
            let c = st().cfg();
            let mut history: Vec<Value> = st().lock().history.iter().rev()
                .filter(|m| m["peer"] == pid.as_str()).take(500).map(public_msg).collect();
            history.reverse();
            req.send_json(json!({"me": {"name": c.name, "host": crate::state::hostname()},
                                 "phone": {"id": pid, "name": st().label(&pid)},
                                 "lang": c.lang, "history": history}))
        }
        ("POST", "/m/api/hello") => {
            let name: String = req.json()["name"].as_str().unwrap_or("").trim().chars().take(60).collect();
            if !name.is_empty() {
                let changed = {
                    let mut g = st().lock();
                    let changed = g.cfg.known.get(&pid) != Some(&name);
                    if changed {
                        g.cfg.known.insert(pid.clone(), name);
                    }
                    changed
                };
                if changed {
                    st().save_cfg();
                    st().emit("peers", st().peers_event());
                }
            }
            req.send_json(json!({"ok": true}))
        }
        ("GET", "/m/api/events") => events(req, pid),
        ("POST", "/m/api/text") => {
            let text = req.json()["text"].as_str().unwrap_or("").to_string();
            if text.trim().is_empty() {
                return req.fail(400, "empty");
            }
            if let Some((code, msg)) = crate::guard::admit(&pid) {
                return req.fail(code, &msg);
            }
            if let Some((code, msg)) = crate::guard::ask(&pid, &crate::i18n::t0("ask_text"), Duration::from_secs(60)) {
                return req.fail(code, &msg);
            }
            st().add_msg(json!({"id": new_id(), "peer": pid, "dir": "in", "type": "text", "text": text,
                                "ts": now_ms(), "status": "received"}));
            req.send_json(json!({"ok": true}));
            crate::window::notify_incoming(&pid, &text);
            crate::window::maybe_open();
        }
        ("POST", "/m/api/cancel") => {
            let id = req.json()["id"].as_str().unwrap_or("").to_string();
            let mine = st().find_msg(&id).is_some_and(|m| m["peer"] == pid.as_str() && m["dir"] == "in");
            let ok = mine && crate::cancel::cancel_by_peer(&id, &pid);
            req.send_json(json!({"ok": ok}))
        }
        ("POST", "/m/api/upload") => upload(req, pid),
        ("GET", p) if p.starts_with("/m/api/file/") => {
            let id = p.rsplit('/').next().unwrap_or("").to_string();
            file(req, &pid, &id)
        }
        _ => req.fail(404, "not found"),
    }
}

/// Link dari QR: simpan token di cookie dan langsung tampilkan halaman (tanpa redirect:
/// redirect dari navigasi lintas situs bisa membuat cookie tidak ikut). Token dibuang dari
/// alamat oleh halaman sendiri (history.replaceState).
fn link(req: &mut Request, t: &str) {
    if token().is_empty() || t != token() {
        return expired(req);
    }
    let old = cookie(req, "ldp");
    let pid = if valid_pid(&old) { old } else { format!("{PREFIX}{}", &new_id()[..16]) };
    let attrs = format!("Path=/m; Max-Age={COOKIE_AGE}; HttpOnly; SameSite=Lax");
    let extra = format!("Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nSet-Cookie: ldt={t}; {attrs}\r\nSet-Cookie: ldp={pid}; {attrs}\r\n");
    req.send_bytes(200, "text/html; charset=utf-8", M_HTML.as_bytes(), &extra);
}

fn expired(req: &mut Request) {
    let id = st().cfg().lang == "id";
    let (title, body) = if id {
        ("Link tidak berlaku", "Buka LanDrop di laptop, klik tombol HP, lalu pindai QR code-nya lagi.")
    } else {
        ("Link expired", "Open LanDrop on the laptop, click the phone button, then scan the QR code again.")
    };
    let html = format!(r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>LanDrop</title><style>body{{font-family:system-ui,sans-serif;background:#15181d;color:#e8eaed;display:grid;place-items:center;min-height:90vh;margin:0;text-align:center;padding:20px}}
h2{{margin:0 0 10px}}p{{color:#9aa1ab;max-width:320px;line-height:1.5}}.l{{font-size:48px}}</style></head>
<body><div><div class="l">⇄</div><h2>{title}</h2><p>{body}</p></div></body></html>"#);
    req.close = true;
    req.send_bytes(403, "text/html; charset=utf-8", html.as_bytes(), "Cache-Control: no-store\r\n");
}

struct Conn(String);

impl Drop for Conn {
    fn drop(&mut self) {
        let gone = {
            let mut on = ONLINE.lock().unwrap();
            let n = on.get(&self.0).copied().unwrap_or(1);
            if n <= 1 {
                on.remove(&self.0);
                true
            } else {
                on.insert(self.0.clone(), n - 1);
                false
            }
        };
        if gone {
            crate::log!("phone disconnected: {}", st().label(&self.0));
            st().emit("peers", st().peers_event());
        }
    }
}

fn events(req: &mut Request, pid: String) {
    req.close = true;
    if req.head(200, "text/event-stream", None, "Cache-Control: no-store\r\n").is_err() {
        return;
    }
    let (tx, rx) = mpsc::channel::<String>();
    SUBS.lock().unwrap().push((pid.clone(), tx));
    let first = {
        let mut on = ONLINE.lock().unwrap();
        let n = on.entry(pid.clone()).or_insert(0);
        *n += 1;
        *n == 1
    };
    let _conn = Conn(pid.clone());
    if first {
        crate::log!("phone connected: {} ({})", st().label(&pid), req.client);
        st().emit("peers", st().peers_event());
    }
    let tok = token();
    if req.writer.write_all(b"retry: 2000\n\n").is_err() {
        return;
    }
    loop {
        let data = match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(s) => s,
            Err(mpsc::RecvTimeoutError::Timeout) => ": ping\n\n".to_string(),
            Err(_) => return,
        };
        if crate::guard::is_blocked(&pid) {
            return;
        }
        if token() != tok {
            // "Link baru" di laptop: putuskan HP ini
            let _ = req.writer.write_all(b"event: relink\ndata: {}\n\n");
            return;
        }
        if req.writer.write_all(data.as_bytes()).and_then(|_| req.writer.flush()).is_err() {
            return;
        }
    }
}

/// File dari HP. Body = isi file apa adanya (dikirim browser langsung dari penyimpanan HP).
fn upload(req: &mut Request, pid: String) {
    req.close = true;
    let name = transfer::safe_name(req.query.get("name").map(|s| s.as_str()).unwrap_or("file"));
    let total = req.content_length();
    if req.query.get("id").is_some_and(|i| crate::cancel::is_cancelled(i)) {
        return req.fail(410, &t0("cancelled")); // browser mengulang POST sendiri kalau koneksinya diputus
    }
    if let Some((code, msg)) = crate::guard::admit(&pid) {
        return req.fail(code, &msg);
    }
    if let Some((code, msg)) = crate::guard::ask(&pid, &name, Duration::from_secs(60)) {
        return req.fail(code, &msg);
    }
    let folder = PathBuf::from(st().cfg().save_dir);
    let _ = fs::create_dir_all(&folder);
    let path = transfer::reserve_path(&folder, &name, false);
    let fname = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name.clone());
    // halaman HP memilih id sendiri supaya bisa membatalkan unggahannya
    let mid = req.query.get("id").filter(|i| i.len() == 32 && i.bytes().all(|b| b.is_ascii_hexdigit()) && st().find_msg(i).is_none())
        .cloned().unwrap_or_else(new_id);
    st().add_msg(json!({"id": mid, "peer": pid, "dir": "in", "type": "file", "name": fname, "size": total,
                        "mime": transfer::mime_of(&fname), "ts": now_ms(), "status": "receiving",
                        "path": path.to_string_lossy()}));
    crate::window::maybe_open();
    let part = transfer::part_of(&path);
    let res: io::Result<()> = (|| {
        let mut f = File::create(&part)?;
        let mut buf = vec![0u8; CHUNK];
        let (mut done, start, mut last) = (0u64, Instant::now(), Instant::now() - Duration::from_secs(1));
        while done < total {
            let want = ((total - done).min(CHUNK as u64)) as usize;
            let n = req.read_body(&mut buf[..want])?;
            if crate::cancel::is_cancelled(&mid) {
                return Err(io::Error::other(t0("cancelled")));
            }
            if n == 0 {
                return Err(io::Error::other(t0("conn_cut")));
            }
            f.write_all(&buf[..n])?;
            done += n as u64;
            if last.elapsed() > Duration::from_millis(250) {
                last = Instant::now();
                let speed = done as f64 / start.elapsed().as_secs_f64().max(0.001);
                st().emit("progress", json!({"id": mid, "done": done, "total": total, "speed": speed}));
            }
        }
        f.flush()
    })();
    let m = st().find_msg(&mid).unwrap_or(Value::Null);
    match res.and_then(|_| transfer::finish_received(&m, &pid, &part, &path)) {
        Ok(()) => req.send_json(json!({"ok": true, "id": mid})),
        Err(_) if crate::cancel::is_cancelled(&mid) => {
            let _ = fs::remove_file(&part);
            req.fail(410, &t0("cancelled"));
        }
        Err(e) => {
            crate::log!("upload from phone {} stopped: {e}", st().label(&pid));
            let _ = fs::remove_file(&part);
            st().set_status(&mid, "failed", Some(e.to_string()));
            req.fail(500, &e.to_string());
        }
    }
}

/// File dari laptop untuk HP ini (atau gambar yang dikirim HP, untuk pratinjau).
fn file(req: &mut Request, pid: &str, id: &str) {
    let Some(m) = st().find_msg(id).filter(|m| m["peer"] == pid) else {
        return req.fail(404, &t0("file_missing"));
    };
    let path = m["path"].as_str().map(PathBuf::from);
    let found: Option<(Box<dyn io::Read>, u64)> = match path {
        Some(p) if m["folder"].is_number() && p.is_dir() => crate::folder::scan(&p, m["name"].as_str().unwrap_or("folder")).ok()
            .map(|plan| { let n = plan.total; (Box::new(crate::folder::Stream::new(std::sync::Arc::new(plan))) as Box<dyn io::Read>, n) }),
        Some(p) if p.is_file() => File::open(&p).ok().and_then(|f| f.metadata().ok().map(|md| (Box::new(f) as Box<dyn io::Read>, md.len()))),
        _ => None,
    };
    let Some((mut f, size)) = found else { return req.fail(404, &t0("file_missing")) };
    let m = public_msg(&m);
    let mime = m["mime"].as_str().unwrap_or("application/octet-stream");
    let dl = req.query.get("dl").is_some();
    let name = m["name"].as_str().unwrap_or("file");
    let enc = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string();
    let ascii: String = name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
    let extra = format!("Cache-Control: private, max-age=3600\r\nContent-Disposition: {}; filename=\"{ascii}\"; filename*=UTF-8''{enc}\r\n",
                        if dl { "attachment" } else { "inline" });
    if req.head(200, mime, Some(size), &extra).is_err() {
        return;
    }
    match io::copy(&mut f, &mut req.writer) {
        Ok(n) if n == size => {
            if dl && m["dir"] == "out" && !m["fetched"].as_bool().unwrap_or(false) {
                st().update_msg(id, |o| {
                    o.insert("fetched".into(), json!(true));
                });
            }
        }
        _ => req.close = true,
    }
}

/// Alamat untuk QR, mis. http://192.168.1.25:47801/m?t=…
pub fn link_url(ip: &str) -> String {
    format!("http://{ip}:{}/m?t={}", crate::env().http_port, token())
}

/// QR code sebagai SVG (hitam di atas putih, dengan margin).
pub fn qr_svg(text: &str) -> Option<String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let n = qr.size();
    let b = 3;
    let mut d = String::new();
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                d += &format!("M{},{}h1v1h-1z", x + b, y + b);
            }
        }
    }
    let s = n + 2 * b;
    Some(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}" shape-rendering="crispEdges"><rect width="100%" height="100%" fill="#fff"/><path d="{d}" fill="#000"/></svg>"##))
}
