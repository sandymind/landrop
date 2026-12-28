//! Membatalkan transfer, dari pengirim maupun penerima (sama dengan Cancel.kt di aplikasi Android).
//! Perangkat lain diberi tahu lewat POST /peer/file-cancel {id}. Versi lama tidak mengenal rute itu:
//! koneksinya diputus, dan kalau ia mencoba melanjutkan, dijawab 410.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use crate::i18n::t0;
use crate::net::{Conn, Request};
use crate::state::st;
use crate::transfer::{part_of, peer_json, ALL};

/// id pesan, atau "id@perangkat" bila satu penerima menolak kiriman ke semua perangkat.
static FLAGS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static SOCKS: Mutex<Vec<(String, String, TcpStream)>> = Mutex::new(vec![]);

fn flag(key: String) {
    FLAGS.lock().unwrap().get_or_insert_with(HashSet::new).insert(key);
}

pub fn is_cancelled(mid: &str) -> bool {
    FLAGS.lock().unwrap().as_ref().is_some_and(|s| s.contains(mid))
}

/// Kiriman ini ke perangkat ini harus berhenti?
pub fn stopped(mid: &str, pid: &str) -> bool {
    FLAGS.lock().unwrap().as_ref().is_some_and(|s| s.contains(mid) || s.contains(&format!("{mid}@{pid}")))
}

/// Tidur yang langsung selesai kalau dibatalkan.
pub fn sleep(mid: &str, pid: &str, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end && !stopped(mid, pid) {
        thread::sleep(Duration::from_millis(200));
    }
}

/// Koneksi kirim yang sedang berjalan; diputus saat dibatalkan supaya tidak menunggu timeout.
pub struct Sock(String, String);

impl Sock {
    pub fn new(mid: &str, pid: &str, c: &Conn) -> Self {
        if let Some(s) = c.socket() {
            SOCKS.lock().unwrap().push((mid.into(), pid.into(), s));
        }
        Sock(mid.into(), pid.into())
    }
}

impl Drop for Sock {
    fn drop(&mut self) {
        SOCKS.lock().unwrap().retain(|(m, p, _)| !(*m == self.0 && *p == self.1));
    }
}

fn cut(mid: &str, pid: Option<&str>) {
    for (m, p, s) in SOCKS.lock().unwrap().iter() {
        if m == mid && pid.is_none_or(|x| x == p) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

/// Tandai batal di perangkat ini. Some(status lama) bila transfernya memang masih berjalan.
fn stop(mid: &str, by_peer: bool) -> Option<String> {
    let old = st().find_msg(mid)?;
    let was = old["status"].as_str().unwrap_or("").to_string();
    // pengirim memutus koneksi dulu, kabar batalnya menyusul: di sini statusnya sudah "failed"
    let cut_off = by_peer && old["dir"] == "in" && was == "failed";
    if !cut_off && !matches!(was.as_str(), "waiting" | "sending" | "receiving") {
        return None;
    }
    flag(mid.into()); // sebelum status diganti: thread transfer tidak boleh menimpanya dengan "failed"
    if cut_off {
        st().set_status(mid, "cancelled", None);
    } else {
        st().update_active(mid, "cancelled")?;
    }
    let m = st().update_msg(mid, |m| {
        m.insert("error".into(), Value::Null);
        m.remove("retry");
        if by_peer {
            m.insert("by_peer".into(), json!(true));
        }
    })?;
    cut(mid, None);
    if m["dir"] == "in" {
        // kalau file masih dibuka penerimanya, thread itu yang menghapus
        if let Some(p) = m["path"].as_str() {
            let _ = std::fs::remove_file(part_of(Path::new(p)));
        }
    }
    crate::log!("transfer cancelled {}: {}", if by_peer { "by the other device" } else { "here" }, st().label(m["peer"].as_str().unwrap_or("")));
    Some(was)
}

fn tell(mid: &str, target: &str) {
    let peers = if target == ALL { st().public_peers() } else { st().peer(target).into_iter().collect() };
    for p in peers {
        let mid = mid.to_string();
        thread::spawn(move || {
            let _ = peer_json(&p.ip, p.port, p.enc, "POST", "/peer/file-cancel", Some(&json!({"id": mid})), 5);
        });
    }
}

/// Tombol Batal di jendela.
pub fn cancel(mid: &str) -> bool {
    let Some(was) = stop(mid, false) else { return false };
    if was != "waiting" {
        if let Some(m) = st().find_msg(mid) {
            tell(mid, m["peer"].as_str().unwrap_or(""));
        }
    }
    true
}

/// Batalkan semua di satu percakapan; yang menunggu dulu supaya tidak sempat mulai.
pub fn cancel_all(peer: &str) -> usize {
    let ids = |want: &[&str]| -> Vec<String> {
        st().lock().history.iter().filter(|m| m["peer"] == peer && want.contains(&m["status"].as_str().unwrap_or("")))
            .filter(|m| m["type"] == "file").filter_map(|m| m["id"].as_str().map(String::from)).collect()
    };
    let mut n = 0;
    for id in ids(&["waiting"]).into_iter().chain(ids(&["sending", "receiving"])) {
        n += cancel(&id) as usize;
    }
    n
}

pub fn cancel_by_peer(mid: &str, _pid: &str) -> bool {
    stop(mid, true).is_some()
}

/// Penerima `pid` membatalkan kiriman kita.
pub fn by_receiver(mid: &str, pid: &str) {
    let all = st().find_msg(mid).is_some_and(|m| m["peer"] == ALL);
    if all {
        flag(format!("{mid}@{pid}"));
        cut(mid, Some(pid));
    } else {
        stop(mid, true);
    }
}

/// POST /peer/file-cancel {id}
pub fn peer_cancel(req: &mut Request) {
    let pid = req.header("X-From").to_string();
    let id = req.json()["id"].as_str().unwrap_or("").to_string();
    match st().find_msg(&id) {
        Some(m) if m["peer"] == pid.as_str() => {
            if m["dir"] == "out" { by_receiver(&id, &pid) } else { stop(&id, true); }
        }
        Some(m) if m["peer"] == ALL && m["dir"] == "out" => by_receiver(&id, &pid),
        Some(_) => return req.fail(403, &t0("blocked")),
        None => {}
    }
    req.send_json(json!({"ok": true}));
}
