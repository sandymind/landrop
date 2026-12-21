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
