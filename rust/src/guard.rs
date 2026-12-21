//! Blokir pengirim + anti-banjir (sama dengan Guard.kt di aplikasi Android).
use crate::i18n::t0;
use crate::state::st;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LIMIT: usize = 30;
const WINDOW: Duration = Duration::from_secs(60);
static RECENT: Mutex<Option<HashMap<String, VecDeque<Instant>>>> = Mutex::new(None);
static BURST: Mutex<Option<(String, usize, Instant)>> = Mutex::new(None);

pub fn is_blocked(pid: &str) -> bool {
    !pid.is_empty() && st().lock().cfg.blocked.contains_key(pid)
}

/// Kiriman baru (file/teks): None = boleh; Some((kode, pesan)) = tolak.
pub fn admit(pid: &str) -> Option<(u16, String)> {
    if is_blocked(pid) {
        return Some((403, t0("blocked")));
    }
    let now = Instant::now();
    let mut g = RECENT.lock().unwrap();
    let q = g.get_or_insert_with(HashMap::new).entry(pid.to_string()).or_default();
    while q.front().is_some_and(|t| now.duration_since(*t) > WINDOW) {
        q.pop_front();
    }
    if q.len() >= LIMIT {
        if q.len() == LIMIT {
            q.push_back(now);
            crate::log!("flood from {}: over {LIMIT} items/min, refusing", st().label(pid));
        }
        return Some((429, t0("flood")));
    }
    q.push_back(now);
    None
}

/// Berapa kiriman beruntun (jeda < 60 detik) dari pengirim ini, untuk menggabung notifikasi.
pub fn burst(pid: &str) -> usize {
    let now = Instant::now();
    let mut g = BURST.lock().unwrap();
    match g.as_mut() {
        Some((p, n, t)) if p == pid && now.duration_since(*t) < WINDOW => {
            *n += 1;
            *t = now;
            *n
        }
        _ => {
            *g = Some((pid.to_string(), 1, now));
            1
        }
    }
}

pub fn block(pid: &str) {
    if pid.is_empty() || pid == st().cfg().id {
        return;
    }
    let name = st().label(pid);
    {
        let mut g = st().lock();
        g.cfg.blocked.insert(pid.to_string(), name.clone());
        g.cfg.trusted.retain(|t| t != pid);
        g.peers.remove(pid);
    }
    st().save_cfg();
    crate::phone::kick(pid);
    crate::log!("blocked {name} ({pid})");
    st().emit("peers", st().peers_event());
}

pub fn unblock(pid: &str) {
    let name = st().lock().cfg.blocked.remove(pid);
    if let Some(name) = name {
        st().save_cfg();
        crate::log!("unblocked {name} ({pid})");
        st().emit("peers", st().peers_event());
    }
}

// ---------------------------------------------------------------- tanya dulu
use std::sync::{Arc, Condvar};

type Pending = Arc<(Mutex<Option<bool>>, Condvar)>;
static PENDING: Mutex<Option<HashMap<String, Pending>>> = Mutex::new(None);
const ASK_FOR: Duration = Duration::from_secs(120);

fn is_trusted(pid: &str) -> bool {
    let g = st().lock();
    g.cfg.trusted.iter().any(|t| t == pid) || g.history.iter().any(|m| m["peer"] == pid)
}

/// Kiriman pertama dari perangkat baru (jika "Tanya dulu" aktif): tanya pengguna, tunggu maks `wait`.
/// None = boleh lanjut.
pub fn ask(pid: &str, what: &str, wait: Duration) -> Option<(u16, String)> {
    if !st().cfg().ask_new || pid.is_empty() || is_trusted(pid) {
        return None;
    }
    let (p, fresh) = {
        let mut g = PENDING.lock().unwrap();
        let map = g.get_or_insert_with(HashMap::new);
        match map.get(pid) {
            Some(p) => (p.clone(), false),
            None => {
                let p: Pending = Arc::new((Mutex::new(None), Condvar::new()));
                map.insert(pid.to_string(), p.clone());
                (p, true)
            }
        }
    };
    if fresh {
        let from = st().label(pid);
        crate::log!("ask: {from} ({pid}) wants to send, waiting for the user");
        st().emit("ask", serde_json::json!({"peer": pid, "from": from, "what": what}));
        crate::window::ask_attention(&from);
        let (pid2, p2) = (pid.to_string(), p.clone());
        std::thread::spawn(move || {
            std::thread::sleep(ASK_FOR);
            let expired = {
                let mut g = PENDING.lock().unwrap();
                let map = g.get_or_insert_with(HashMap::new);
                if map.get(&pid2).is_some_and(|x| Arc::ptr_eq(x, &p2)) {
                    map.remove(&pid2);
                    true
                } else {
                    false
                }
            };
            if expired {
                crate::log!("ask: no answer for {}", st().label(&pid2));
                st().emit("ask_done", serde_json::json!({"peer": pid2}));
            }
        });
    }
    let (lock, cv) = &*p;
    let g = lock.lock().unwrap();
    let (g, _) = cv.wait_timeout_while(g, wait, |v| v.is_none()).unwrap();
    match *g {
        Some(true) => None,
        Some(false) => Some((403, t0("blocked"))),
        None => Some((403, t0("ask_pending"))),
    }
}

pub fn answer(pid: &str, allow: bool) {
    let p = PENDING.lock().unwrap().get_or_insert_with(HashMap::new).remove(pid);
    if allow {
        let mut g = st().lock();
        if !g.cfg.trusted.iter().any(|t| t == pid) {
            g.cfg.trusted.push(pid.to_string());
        }
    }
    if allow {
        st().save_cfg();
    }
    crate::log!("ask: {} {}", st().label(pid), if allow { "allowed" } else { "declined" });
    if let Some(p) = p {
        *p.0.lock().unwrap() = Some(allow);
        p.1.notify_all();
    }
    st().emit("ask_done", serde_json::json!({"peer": pid}));
}

pub fn asking() -> serde_json::Value {
    let g = PENDING.lock().unwrap();
    let list: Vec<_> = g.as_ref().map(|m| m.keys().map(|k| serde_json::json!({"peer": k, "from": st().label(k)})).collect()).unwrap_or_default();
    serde_json::json!(list)
}
