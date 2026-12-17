//! Temukan perangkat LanDrop lain lewat UDP broadcast, plus perangkat yang ditambah manual (IP).

use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use crate::state::st;
use crate::{env, net, transfer};

fn packet(reply: bool) -> Vec<u8> {
    let c = st().cfg();
    json!({"app": "landrop", "v": 1, "id": c.id, "name": c.name, "host": crate::state::hostname(), "port": env().http_port, "enc": 1,
           "kt": st().key_tag(), "reply": reply}).to_string().into_bytes()
}

fn socket() -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, env().udp_port)).into())?;
    let u: UdpSocket = s.into();
    u.set_read_timeout(Some(Duration::from_secs(1)))?;
    Ok(u)
}

pub fn discovery_loop() {
    let sock = loop {
        match socket() {
            Ok(s) => break s,
            Err(_) => std::thread::sleep(Duration::from_secs(3)),
        }
    };
    let mut last = Instant::now() - Duration::from_secs(10);
    let mut buf = [0u8; 4096];
    loop {
        if last.elapsed() > Duration::from_secs(3) {
            last = Instant::now();
            let mut targets = vec![Ipv4Addr::BROADCAST];
            for i in net::local_ifs() {
                if !targets.contains(&i.broadcast) {
                    targets.push(i.broadcast);
                }
            }
            let p = packet(false);
            for t in targets {
                let _ = sock.send_to(&p, (t, env().udp_port));
            }
            st().expire_peers();
        }
        let Ok((n, addr)) = sock.recv_from(&mut buf) else { continue };
        let Ok(d) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
        let id = d["id"].as_str().unwrap_or("");
        if d["app"] != "landrop" || id.is_empty() || id == st().cfg().id || d["kt"].as_str() != Some(&st().key_tag()) {
            continue;
        }
        let name: String = d["name"].as_str().unwrap_or("?").chars().take(60).collect();
        let host: String = d["host"].as_str().unwrap_or("").chars().take(60).collect();
        let port = d["port"].as_u64().unwrap_or(env().http_port as u64) as u16;
        let enc = d["enc"].as_u64() == Some(1);
        let is_new = st().touch_peer(id, &name, &host, &addr.ip().to_string(), port, false, Some(enc));
        if is_new && !d["reply"].as_bool().unwrap_or(false) {
            let _ = sock.send_to(&packet(true), addr);
        }
    }
}

/// Alamat manual yang ternyata LanDrop lama (tanpa enkripsi).
static PLAIN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// /peer/hello ke perangkat manual. Dicoba lewat kanal terenkripsi dulu supaya header auth
/// tidak terlihat di jaringan; jalur polos hanya untuk alamat yang terbukti versi lama.
fn hello(addr: &str, host: &str, port: u16) -> Option<serde_json::Value> {
    let plain_known = PLAIN.lock().unwrap().iter().any(|x| x == addr);
    if !plain_known {
        if let Ok(info) = transfer::peer_json(host, port, true, "GET", "/peer/hello", None, 3) {
            return Some(info);
        }
    }
    let info = transfer::peer_json(host, port, false, "GET", "/peer/hello", None, 3).ok()?;
    let mut plain = PLAIN.lock().unwrap();
    if info["enc"].as_u64() == Some(1) {
        plain.retain(|x| x != addr); // sudah diperbarui
    } else if !plain_known {
        plain.push(addr.to_string());
    }
    Some(info)
}

pub fn manual_loop() {
    loop {
        for a in st().cfg().manual {
            let (host, port) = match a.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().unwrap_or(env().http_port)),
                None => (a.clone(), env().http_port),
            };
            if let Some(info) = hello(&a, &host, port) {
                let id = info["id"].as_str().unwrap_or("");
                if !id.is_empty() && id != st().cfg().id {
                    st().touch_peer(id, info["name"].as_str().unwrap_or(&host), info["host"].as_str().unwrap_or(""), &host, port, true,
                                   Some(info["enc"].as_u64() == Some(1)));
                }
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}
