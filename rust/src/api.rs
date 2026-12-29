//! Rute HTTP: /api/* untuk jendela (hanya dari komputer ini) dan /peer/* untuk perangkat lain.

use serde_json::{json, Value};
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use crate::i18n::t0;
use crate::net::Request;
use crate::state::st;
use crate::{install, transfer, update, window, winutil, APP};

const UI_HTML: &str = include_str!("../../ui.html");
pub const ICON: &[u8] = include_bytes!("../../icon.ico");
const LOGO: &[u8] = include_bytes!("../../sandymind-logo.png");
const QRIS: &[u8] = include_bytes!("../../qris.jpg");

pub fn handle(req: &mut Request) {
    if req.path.starts_with("/peer/") {
        if req.header("X-LanDrop-Auth") != st().auth() {
            return req.fail(403, &t0("bad_key"));
        }
        if crate::guard::is_blocked(req.header("X-From")) {
            return req.fail(403, &t0("blocked"));
        }
        return match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/peer/hello") => {
                let c = st().cfg();
                req.send_json(json!({"id": c.id, "name": c.name, "host": crate::state::hostname(), "version": crate::VERSION, "enc": 1}))
            }
            ("GET", "/peer/file-offset") => transfer::peer_file_offset(req),
            ("POST", "/peer/text") => transfer::peer_text(req),
            ("POST", "/peer/file") => transfer::peer_file(req),
            ("POST", "/peer/file-done") => transfer::peer_file_done(req),
            ("POST", "/peer/file-cancel") => crate::cancel::peer_cancel(req),
            _ => req.fail(404, "not found"),
        };
    }
    if req.path == "/m" || req.path.starts_with("/m/") {
        return crate::phone::handle(req);
    }
    if !is_local_ui(req) {
        return req.fail(403, "forbidden");
    }
    match req.method.as_str() {
        "GET" => get(req),
        "POST" => post(req),
        _ => req.fail(404, "not found"),
    }
}

fn host_only(h: &str) -> &str {
    let h = h.trim();
    if let Some(rest) = h.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    h.split(':').next().unwrap_or("")
}

/// Hanya jendela LanDrop di komputer ini: cegah DNS rebinding & website lain memanggil API lokal.
fn is_local_ui(req: &Request) -> bool {
    if !req.client.is_loopback() {
        return false;
    }
    if !matches!(host_only(req.header("Host")), "localhost" | "127.0.0.1") {
        return false;
    }
    let origin = req.header("Origin");
    if !origin.is_empty() {
        let host = origin.split("://").nth(1).unwrap_or("");
        if !matches!(host_only(host.split('/').next().unwrap_or("")), "localhost" | "127.0.0.1") {
            return false;
        }
    }
    true
}

fn get(req: &mut Request) {
    let path = req.path.clone();
    match path.as_str() {
        "/" | "/index.html" => req.send_bytes(200, "text/html; charset=utf-8", UI_HTML.as_bytes(), "Cache-Control: no-store\r\n"),
        "/icon.ico" => req.send_bytes(200, "image/x-icon", ICON, "Cache-Control: max-age=3600\r\n"),
        "/qris.jpg" => req.send_bytes(200, "image/jpeg", QRIS, "Cache-Control: max-age=3600\r\n"),
        "/sandymind-logo.png" => req.send_bytes(200, "image/png", LOGO, "Cache-Control: max-age=3600\r\n"),
        "/api/ping" => req.send_json(json!({"app": APP, "id": st().cfg().id})),
        "/api/state" => {
            let show_about = !st().about_shown.swap(true, std::sync::atomic::Ordering::SeqCst);
            req.send_json(json!({"me": st().me(), "peers": st().public_peers(), "known": st().known(), "aliases": st().lock().cfg.aliases.clone(), "phones": crate::phone::online(),
                                 "blocked": st().lock().cfg.blocked.clone(), "asking": crate::guard::asking(),
                                 "history": st().history_tail(3000), "settings": st().settings(),
                                 "show_about": show_about, "native": window::is_native()}))
        }
        "/api/update" => {
            let force = req.query.get("force").map(|v| v == "1").unwrap_or(false);
            match update::check(force) {
                Ok(v) => req.send_json(v),
                Err(e) => req.send_json_code(502, &json!({"error": t0("update_fail"), "detail": e})),
            }
        }
        "/api/events" => sse(req),
        "/api/phone" => {
            let ips = crate::net::local_ips();
            let urls: Vec<String> = ips.iter().map(|ip| crate::phone::link_url(ip)).collect();
            req.send_json(json!({"ips": ips, "urls": urls}))
        }
        "/api/phone-qr" => {
            let ip = req.query.get("ip").cloned().unwrap_or_default();
            if !crate::net::local_ips().contains(&ip) {
                return req.fail(404, "ip");
            }
            match crate::phone::qr_svg(&crate::phone::link_url(&ip)) {
                Some(svg) => req.send_bytes(200, "image/svg+xml", svg.as_bytes(), "Cache-Control: no-store\r\n"),
                None => req.fail(500, "qr"),
            }
        }
        p if p.starts_with("/api/file/") => {
            let id = p.rsplit('/').next().unwrap_or("");
            let m = st().find_msg(id);
            let file = m.as_ref().and_then(|m| m["path"].as_str()).map(PathBuf::from).filter(|p| p.is_file());
            match file {
                Some(f) => {
                    let mime = m.as_ref().and_then(|m| m["mime"].as_str()).unwrap_or("application/octet-stream").to_string();
                    serve_file(req, &f, &mime)
                }
                None => req.fail(404, &t0("file_missing")),
            }
        }
        _ => req.fail(404, "not found"),
    }
}

fn serve_file(req: &mut Request, p: &PathBuf, mime: &str) {
    let Ok(mut f) = File::open(p) else { return req.fail(404, &t0("file_missing")) };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if req.head(200, mime, Some(size), "Cache-Control: max-age=3600\r\n").is_ok() {
        if io::copy(&mut f, &mut req.writer).is_err() {
            req.close = true;
        }
    }
}

fn sse(req: &mut Request) {
    req.close = true;
    if req.head(200, "text/event-stream", None, "Cache-Control: no-store\r\n").is_err() {
        return;
    }
    let (tx, rx) = mpsc::channel::<String>();
    st().subscribe(tx);
    if req.writer.write_all(b"retry: 1500\n\n").is_err() {
        return;
    }
    loop {
        let data = match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(s) => s,
            Err(mpsc::RecvTimeoutError::Timeout) => ": ping\n\n".to_string(),
            Err(_) => return,
        };
        if req.writer.write_all(data.as_bytes()).and_then(|_| req.writer.flush()).is_err() {
            return;
        }
    }
}

fn post(req: &mut Request) {
    let path = req.path.clone();
    match path.as_str() {
        "/api/send-text" => {
            let b = req.json();
            let peer = b["peer"].as_str().unwrap_or("").to_string();
            let text = b["text"].as_str().unwrap_or("").to_string();
            match transfer::send_text(peer, text) {
                Ok(id) => req.send_json(json!({"ok": true, "id": id})),
                Err(e) => req.fail(409, &e),
            }
        }
        "/api/send-file" => transfer::api_send_file(req),
        "/api/cancel" => {
            // {id}: satu transfer; {peer}: semua yang berjalan/menunggu di percakapan itu
            let b = req.json();
            let n = match b["peer"].as_str() {
                Some(peer) => crate::cancel::cancel_all(peer),
                None => crate::cancel::cancel(b["id"].as_str().unwrap_or("")) as usize,
            };
            req.send_json(json!({"ok": n > 0, "count": n}))
        }
        "/api/settings" => settings(req),
        "/api/phone-reset" => {
            st().lock().cfg.phone_token = crate::phone::new_token();
            st().save_cfg();
            crate::phone::kick_all();
            req.send_json(json!({"ok": true}))
        }
        "/api/answer" => {
            let b = req.json();
            let id = b["id"].as_str().unwrap_or("").to_string();
            if id.is_empty() {
                return req.fail(400, "id");
            }
            crate::guard::answer(&id, b["allow"].as_bool().unwrap_or(false));
            req.send_json(json!({"ok": true}))
        }
        "/api/block" | "/api/unblock" => {
            let id = req.json()["id"].as_str().unwrap_or("").to_string();
            if id.is_empty() {
                return req.fail(400, "id");
            }
            if path == "/api/block" { crate::guard::block(&id) } else { crate::guard::unblock(&id) }
            req.send_json(json!({"ok": true}))
        }
        "/api/alias" => {
            let b = req.json();
            let id = b.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if id.is_empty() {
                return req.fail(400, "id");
            }
            st().set_alias(&id, b.get("alias").and_then(Value::as_str).unwrap_or(""));
            req.send_json(json!({"ok": true}))
        }
        "/api/pick-files" | "/api/pick-folder" | "/api/paste-files" => {
            let peer = req.json()["peer"].as_str().unwrap_or("").to_string();
            let paths: Vec<PathBuf> = if path != "/api/paste-files" {
                if !window::is_native() {
                    return req.send_json(json!({"ok": true, "native": false, "count": 0}));
                }
                let d = rfd::FileDialog::new();
                if path == "/api/pick-folder" { d.pick_folders() } else { d.pick_files() }.unwrap_or_default()
            } else if let Ok(f) = std::env::var("LANDROP_TEST_CLIPBOARD") {
                // hanya untuk uji: daftar path dari file, tanpa menyentuh clipboard pengguna
                std::fs::read_to_string(f).unwrap_or_default().lines().map(PathBuf::from).collect()
            } else {
                winutil::clipboard_files()
            };
            let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
            let n = paths.len();
            if n > 0 {
                transfer::send_paths(peer, paths);
            }
            req.send_json(json!({"ok": true, "native": true, "count": n}))
        }
        "/api/show-window" => {
            let frag = req.json()["fragment"].as_str().unwrap_or("").to_string();
            window::open(if frag == "#about" { "#about" } else { "" });
            req.send_json(json!({"ok": true}))
        }
        "/api/update-start" => match update::start() {
            Ok(()) => req.send_json(json!({"ok": true})),
            Err(e) => req.send_json_code(502, &json!({"error": e})),
        },
        "/api/update-cancel" => {
            update::cancel();
            req.send_json(json!({"ok": true}))
        }
        "/api/update-later" => {
            update::later();
            req.send_json(json!({"ok": true}))
        }
        "/api/open-url" => {
            let link = req.json()["link"].as_str().unwrap_or("").to_string();
            match update::link_url(&link) {
                Some(u) => {
                    winutil::open_url(&u);
                    req.send_json(json!({"ok": true}))
                }
                None => req.fail(400, &t0("bad_link")),
            }
        }
        "/api/open" => {
            let b = req.json();
            if b["what"] == "savedir" {
                winutil::open_save_dir();
                return req.send_json(json!({"ok": true}));
            }
            if b["what"] == "log" {
                let p = crate::log::path();
                if !p.exists() {
                    crate::log!("log opened");
                }
                winutil::open_path(&p);
                return req.send_json(json!({"ok": true}));
            }
            let m = st().find_msg(b["id"].as_str().unwrap_or(""));
            match m.as_ref().and_then(|m| m["path"].as_str()).map(PathBuf::from).filter(|p| p.exists()) {
                Some(p) => {
                    if b["what"] == "folder" { winutil::reveal(&p) } else { winutil::open_path(&p) }
                    req.send_json(json!({"ok": true}))
                }
                None => req.fail(404, &t0("file_missing")),
            }
        }
        "/api/clear" => {
            let peer = req.json()["peer"].as_str().unwrap_or("").to_string();
            st().clear_history(&peer);
            req.send_json(json!({"ok": true}))
        }
        "/api/quit" => {
            req.send_json(json!({"ok": true}));
            let _ = req.writer.flush();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                crate::quit_app();
            });
        }
        _ => req.fail(404, "not found"),
    }
}

fn settings(req: &mut Request) {
    let b = req.json();
    let s = |k: &str| b.get(k).and_then(Value::as_str).map(|v| v.trim().to_string());
    {
        let mut g = st().lock();
        if let Some(n) = s("name") {
            // dikosongkan = kembali ke nama model laptop (atau nama komputer)
            let n = if n.is_empty() { crate::state::device_model().unwrap_or_else(crate::state::hostname) } else { n };
            g.cfg.name = n.chars().take(60).collect();
        }
        if let Some(k) = b.get("key").and_then(Value::as_str) {
            g.cfg.key = k.to_string();
            g.peers.clear();
        }
        if let Some(d) = s("save_dir").filter(|d| !d.is_empty()) {
            let _ = std::fs::create_dir_all(&d);
            g.cfg.save_dir = d;
        }
        if let Some(v) = b.get("open_on_receive").and_then(Value::as_bool) {
            g.cfg.open_on_receive = v;
        }
        if let Some(v) = b.get("ask_new").and_then(Value::as_bool) {
            g.cfg.ask_new = v;
        }
        if let Some(l) = s("lang").filter(|l| crate::i18n::LANGS.contains(&l.as_str())) {
            g.cfg.lang = l;
        }
        if let Some(a) = s("add_manual").filter(|a| !a.is_empty()) {
            if !g.cfg.manual.contains(&a) {
                g.cfg.manual.push(a);
            }
        }
        if let Some(a) = b.get("remove_manual").and_then(Value::as_str) {
            g.cfg.manual.retain(|x| x != a);
        }
    }
    st().save_cfg();
    if let Some(on) = b.get("autostart").and_then(Value::as_bool) {
        install::set_autostart(on);
    }
    st().emit("peers", st().peers_event());
    st().emit("settings", st().settings_event());
    req.send_json(json!({"ok": true, "settings": st().settings()}));
}
