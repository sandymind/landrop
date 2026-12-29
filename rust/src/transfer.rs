//! Kirim & terima file/teks antar perangkat. Protokol sama dengan versi Python:
//! POST /peer/file (X-Offset untuk melanjutkan, X-Verify untuk cek SHA-256 lewat /peer/file-done).

use serde_json::{json, Value};
use crate::hash::Sha256;
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::{cancel, folder};
use crate::i18n::{t, t0};
use crate::net::{self, Request, CHUNK};
use crate::state::{new_id, now_ms, st, Peer};

pub const ALL: &str = "all";
const DIR_MIME: &str = "inode/directory";
const RETRY_WINDOW: Duration = Duration::from_secs(120);
const BUSY_WINDOW: Duration = Duration::from_secs(300);
/// File di bawah ini lewat jalur kecil, supaya foto tidak menunggu video besar selesai.
const SMALL: u64 = 20 * 1024 * 1024;

pub fn auth_headers() -> Vec<(String, String)> {
    let c = st().cfg();
    vec![("X-LanDrop-Auth".into(), st().auth()), ("X-From".into(), c.id),
         ("X-From-Name".into(), net::quote(&c.name)),
         ("X-From-Host".into(), net::quote(&crate::state::hostname()))]
}

pub fn peer_json(ip: &str, port: u16, secure: bool, method: &str, path: &str, body: Option<&Value>, timeout_s: u64) -> Result<Value, String> {
    net::http_json(ip, port, secure, method, path, &auth_headers(), body, Duration::from_secs(timeout_s))
}

pub fn safe_name(name: &str) -> String {
    let base = name.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or("");
    let cleaned: String = base.chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == ' ' || c == '.').to_string();
    let cut: String = cleaned.chars().take(180).collect();
    if cut.is_empty() { "file".into() } else { cut }
}

pub fn unique_path(folder: &Path, name: &str, is_dir: bool) -> PathBuf {
    let p = Path::new(name);
    let (mut stem, mut ext) = (name.to_string(), String::new());
    if let (Some(s), Some(e), false) = (p.file_stem(), p.extension(), is_dir) {
        (stem, ext) = (s.to_string_lossy().into_owned(), format!(".{}", e.to_string_lossy()));
    }
    let mut path = folder.join(name);
    let mut i = 1;
    while path.exists() || part_of(&path).exists() {
        path = folder.join(format!("{stem} ({i}){ext}"));
        i += 1;
    }
    path
}

/// Nama yang belum dipakai + langsung buat .part-nya, supaya dua transfer bersamaan
/// dengan nama file sama tidak menulis ke file yang sama.
pub fn reserve_path(folder: &Path, name: &str, is_dir: bool) -> PathBuf {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = unique_path(folder, name, is_dir);
    let _ = File::create(part_of(&path));
    path
}

pub fn part_of(p: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", p.display()))
}

pub fn mime_of(name: &str) -> String {
    mime_guess::from_path(name).first().map(|m| m.to_string()).unwrap_or_else(|| "application/octet-stream".into())
}

// ---------------------------------------------------------------- kirim
enum SendErr {
    Rejected(String), // ditolak penerima: jangan dicoba ulang
    Busy(String),     // 429: terlalu banyak kiriman per menit, tunggu lalu lanjut
    Cancelled,        // 410: dibatalkan di penerima
    Retry(String),
}

/// Alasan penolakan: isi "error" dari jawaban JSON, tanpa kurung kurawalnya.
fn reason(r: &net::Resp) -> String {
    r.json()["error"].as_str().filter(|e| !e.is_empty()).map(String::from).unwrap_or_else(|| r.text())
}

fn refused(r: &net::Resp) -> SendErr {
    match r.status {
        409 => SendErr::Retry(reason(r)),
        410 => SendErr::Cancelled,
        429 => SendErr::Busy(reason(r)),
        _ => SendErr::Rejected(t("rejected", &[("msg", &reason(r))])),
    }
}

/// Yang dikirim: satu file, atau folder sebagai aliran ZIP.
#[derive(Clone)]
enum Source {
    File(PathBuf),
    Folder(Arc<folder::Plan>),
}

impl Source {
    fn open(&self) -> std::io::Result<Box<dyn Read>> {
        Ok(match self {
            Source::File(p) => Box::new(File::open(p)?),
            Source::Folder(p) => Box::new(folder::Stream::new(p.clone())),
        })
    }
}

/// Isi `buf` sepenuhnya (kepala ZIP kecil-kecil jangan jadi banyak paket). Error = isi berubah.
fn fill(r: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn hash_prefix(f: &mut dyn Read, mut n: u64, h: &mut Sha256) -> std::io::Result<()> {
    let mut buf = vec![0u8; CHUNK];
    while n > 0 {
        let k = f.read(&mut buf[..(n.min(CHUNK as u64) as usize)])?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n -= k as u64;
    }
    Ok(())
}

fn query_offset(p: &Peer, mid: &str) -> Option<u64> {
    peer_json(&p.ip, p.port, p.enc, "GET", &format!("/peer/file-offset?id={mid}"), None, 10)
        .ok()
        .and_then(|v| {
            if v["cancelled"] == true {
                cancel::by_receiver(mid, &p.id);
            }
            v["offset"].as_u64()
        })
}

struct FileInfo<'a> {
    src: &'a Source,
    size: u64,
    name: &'a str,
    mime: &'a str,
    mid: &'a str,
    ts: u64,
}

fn post_file_once(p: &Peer, f: &FileInfo, file: &mut dyn Read, offset: u64, hasher: &mut Sha256,
                  on_progress: &dyn Fn(u64)) -> Result<Value, SendErr> {
    let retry = |e: std::io::Error| SendErr::Retry(e.to_string());
    let mut s = net::connect(&p.ip, p.port, Duration::from_secs(60), p.enc).map_err(retry)?;
    let _sock = cancel::Sock::new(f.mid, &p.id, &s); // Batal memutus koneksi ini
    let mut hs = auth_headers();
    hs.extend([
        ("Content-Type".into(), "application/octet-stream".into()),
        ("X-Name".into(), net::quote(&if matches!(f.src, Source::Folder(_)) { format!("{}.zip", f.name) } else { f.name.into() })),
        ("X-Mime".into(), f.mime.to_string()),
        ("X-Msg-Id".into(), f.mid.to_string()),
        ("X-Ts".into(), f.ts.to_string()),
        ("X-Total".into(), f.size.to_string()),
        ("X-Offset".into(), offset.to_string()),
        ("X-Verify".into(), "1".into()),
    ]);
    if let Source::Folder(plan) = f.src {
        // penerima lama mengabaikan ini dan menyimpan "Nama.zip"
        hs.push(("X-Folder".into(), net::quote(f.name)));
        hs.push(("X-Folder-Files".into(), plan.files.to_string()));
    }
    let head = net::request_head("POST", &net::host_header(&p.ip, p.port), "/peer/file", &hs, f.size - offset);
    let mut buf = vec![0u8; CHUNK];
    let mut done = offset;
    let res: std::io::Result<()> = (|| {
        s.write_all(head.as_bytes())?;
        while done < f.size {
            let n = fill(file, &mut buf[..((f.size - done).min(CHUNK as u64) as usize)]).unwrap_or_else(|e| {
                crate::log!("send to {}: cannot read: {e}", p.name);
                0
            });
            if n == 0 {
                return Err(std::io::Error::other("short"));
            }
            if cancel::stopped(f.mid, &p.id) {
                return Err(std::io::Error::other("cancelled"));
            }
            if s.answered() {
                return Err(std::io::Error::other("answered")); // ditolak: jangan teruskan sisanya
            }
            s.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            done += n as u64;
            on_progress(done);
        }
        Ok(())
    })();
    if let Err(e) = res {
        if done < f.size && e.to_string() == "short" {
            return Err(SendErr::Rejected(t0("file_changed")));
        }
        // penerima mungkin menolak lalu menutup koneksi: coba baca alasannya
        let _ = s.set_read_timeout(Duration::from_secs(2));
        if let Ok(r) = net::read_response(&mut s) {
            if r.status >= 400 && r.status != 409 {
                return Err(refused(&r));
            }
        }
        return Err(SendErr::Retry(e.to_string()));
    }
    let r = net::read_response(&mut s).map_err(retry)?;
    match r.status {
        200 => Ok(r.json()),
        _ => Err(refused(&r)),
    }
}

/// Kirim file dari disk ke satu perangkat. Jika koneksi putus: coba lagi selama 2 menit dan
/// lanjutkan dari byte terakhir yang diterima; hasilnya dicek dengan SHA-256.
fn post_file(p: &Peer, f: &FileInfo, on_progress: &dyn Fn(u64), out_msg: bool) -> Result<(), String> {
    let mut p = p.clone();
    let (mut offset, mut attempts, mut deadline) = (0u64, 0u32, None::<Instant>);
    let mut busy_until = None::<Instant>;
    let stop = |p: &Peer| cancel::stopped(f.mid, &p.id);
    let (res, hasher) = loop {
        if stop(&p) {
            return Err(t0("cancelled_peer"));
        }
        let mut hasher = Sha256::new();
        let mut file = f.src.open().map_err(|e| e.to_string())?;
        if offset > 0 && hash_prefix(&mut *file, offset, &mut hasher).is_err() {
            return Err(t0("file_changed"));
        }
        match post_file_once(&p, f, &mut *file, offset, &mut hasher, on_progress) {
            Ok(v) => break (v, hasher),
            Err(_) if stop(&p) => return Err(t0("cancelled_peer")),
            Err(SendErr::Cancelled) => {
                cancel::by_receiver(f.mid, &p.id);
                return Err(t0("cancelled_peer"));
            }
            Err(SendErr::Busy(e)) => {
                // batas anti-banjir penerima: tunggu giliran, jangan gagal
                if Instant::now() > *busy_until.get_or_insert_with(|| Instant::now() + BUSY_WINDOW) {
                    return Err(e);
                }
                if out_msg {
                    st().update_active(f.mid, "waiting");
                }
                cancel::sleep(f.mid, &p.id, Duration::from_secs(5));
                if out_msg {
                    st().update_active(f.mid, "sending");
                }
            }
            Err(SendErr::Rejected(e)) => {
                crate::log!("send to {} ({}:{} enc={}) rejected: {e}", p.name, p.ip, p.port, p.enc);
                return Err(e);
            }
            Err(SendErr::Retry(e)) => {
                attempts += 1;
                crate::log!("send to {} ({}:{} enc={}) interrupted (attempt from byte {}/{}), retry #{attempts}: {e}",
                            p.name, p.ip, p.port, p.enc, offset, f.size);
                let dl = *deadline.get_or_insert_with(|| Instant::now() + RETRY_WINDOW);
                if Instant::now() > dl {
                    crate::log!("send to {} gave up after {}s", p.name, RETRY_WINDOW.as_secs());
                    return Err(e);
                }
                if out_msg {
                    st().update_msg(f.mid, |m| { m.insert("retry".into(), json!(attempts)); });
                }
                cancel::sleep(f.mid, &p.id, Duration::from_secs((1u64 << attempts.min(4)).min(10)));
                if stop(&p) {
                    return Err(t0("cancelled_peer"));
                }
                if let Some(q) = st().peer(&p.id) {
                    p = q; // alamat IP bisa berubah
                }
                offset = match query_offset(&p, f.mid) {
                    Some(o) if o <= f.size => o,
                    _ => 0, // tidak terjangkau / versi lama: ulang dari awal
                };
                if offset > 0 {
                    crate::log!("send to {}: receiver has {offset} bytes, resuming from there", p.name);
                }
            }
        }
    };
    if attempts > 0 {
        crate::log!("send to {} finished after {attempts} retries", p.name);
    }
    if stop(&p) {
        return Err(t0("cancelled_peer"));
    }
    if let Some(sha) = res["sha256"].as_str() {
        // penerima versi baru: cocokkan checksum sebelum file disimpan
        let ok = sha == hasher.hex();
        if !ok {
            crate::log!("send to {}: checksum mismatch", p.name);
        }
        // jawabannya bisa hilang padahal file sudah tersimpan: tanya lagi, penerima menjawab ok
        let mut tries = 0;
        while let Err(e) = peer_json(&p.ip, p.port, p.enc, "POST", "/peer/file-done", Some(&json!({"id": f.mid, "ok": ok})), 30) {
            tries += 1;
            crate::log!("send to {}: confirmation failed (#{tries}): {e}", p.name);
            if tries >= 4 || stop(&p) {
                return Err(e);
            }
            cancel::sleep(f.mid, &p.id, Duration::from_secs(tries));
        }
        if !ok {
            return Err(t0("checksum_bad"));
        }
    }
    Ok(())
}

pub fn finish_broadcast(mid: &str, results: &[(String, Option<String>)]) {
    let ok = results.iter().filter(|r| r.1.is_none()).count();
    let bad: Vec<String> = results.iter().filter_map(|(n, e)| e.as_ref().map(|e| format!("{n}: {e}"))).collect();
    for b in &bad {
        crate::log!("send to all: failed for {b}");
    }
    let status = if bad.is_empty() { "sent" } else if ok > 0 { "partial" } else { "failed" };
    let total = results.len();
    st().update_msg(mid, |m| {
        m.insert("status".into(), json!(status));
        m.insert("delivered".into(), json!(ok));
        m.insert("total".into(), json!(total));
        m.insert("error".into(), if bad.is_empty() { Value::Null } else { json!(bad.join("; ")) });
        m.remove("retry");
    });
}

/// Kirim satu file (sudah ada di disk) ke perangkat tujuan, paralel jika ke semua perangkat.
fn deliver(mid: &str, target: &str, targets: Vec<Peer>, src: &Source, size: u64, name: &str, mime: &str, ts: u64) {
    if targets.is_empty() {
        st().set_status(mid, "failed", Some(t0(if target == ALL { "no_online" } else { "offline" })));
        return;
    }
    let total = size * targets.len() as u64;
    let prog = Arc::new(Mutex::new((vec![0u64; targets.len()], Instant::now(), Instant::now() - Duration::from_secs(1))));
    let results: Vec<(String, Option<String>)> = thread::scope(|sc| {
        let hs: Vec<_> = targets.iter().enumerate().map(|(i, p)| {
            let prog = prog.clone();
            sc.spawn(move || {
                let fi = FileInfo { src, size, name, mime, mid, ts };
                let on = move |d: u64| {
                    let mut g = prog.lock().unwrap();
                    g.0[i] = d;
                    if g.2.elapsed() > Duration::from_millis(250) {
                        g.2 = Instant::now();
                        let done: u64 = g.0.iter().sum();
                        let speed = done as f64 / g.1.elapsed().as_secs_f64().max(0.001);
                        st().emit("progress", json!({"id": mid, "done": done, "total": total, "speed": speed}));
                    }
                };
                (st().label(&p.id), post_file(p, &fi, &on, true).err())
            })
        }).collect();
        hs.into_iter().map(|h| h.join().unwrap_or(("?".into(), Some("panic".into())))).collect()
    });
    if cancel::is_cancelled(mid) {
        return; // statusnya sudah "cancelled"
    }
    if target == ALL {
        finish_broadcast(mid, &results);
    } else {
        let err = results[0].1.clone();
        st().update_msg(mid, |m| {
            m.insert("status".into(), json!(if err.is_none() { "sent" } else { "failed" }));
            m.insert("error".into(), err.map(Value::from).unwrap_or(Value::Null));
            m.remove("retry");
        });
    }
}

fn targets_for(target: &str) -> Vec<Peer> {
    if target == ALL { st().public_peers() } else { st().peer(target).into_iter().collect() }
}

// ---------------------------------------------------------------- antrean
struct Job {
    mid: String,
    target: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    name: String,
    mime: String,
    ts: u64,
    temp: bool, // salinan sementara: hapus setelah terkirim
}

/// Satu antrean per tujuan, dibagi dua jalur: file kecil dan file besar. Perangkat berbeda berjalan
/// bersamaan; ke perangkat yang sama paling banyak satu file besar + satu file kecil sekaligus.
static LANES: Mutex<BTreeMap<(String, bool), VecDeque<Job>>> = Mutex::new(BTreeMap::new());

fn enqueue(job: Job) {
    let key = (job.target.clone(), job.size < SMALL);
    let mut g = LANES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(q) = g.get_mut(&key) {
        q.push_back(job); // pekerjanya sedang jalan
        return;
    }
    g.insert(key.clone(), VecDeque::from([job]));
    drop(g);
    thread::spawn(move || loop {
        let job = {
            let mut g = LANES.lock().unwrap_or_else(|e| e.into_inner());
            match g.get_mut(&key).and_then(|q| q.pop_front()) {
                Some(j) => j,
                None => {
                    g.remove(&key);
                    return;
                }
            }
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&job)));
        if job.temp {
            let _ = fs::remove_file(&job.path);
        }
    });
}

fn run(j: &Job) {
    if cancel::is_cancelled(&j.mid) {
        return;
    }
    let targets = targets_for(&j.target); // yang online sekarang, bukan saat file di-drop
    if j.target == ALL {
        let names: Vec<String> = targets.iter().map(|p| st().label(&p.id)).collect();
        st().update_msg(&j.mid, |m| { m.insert("targets".into(), json!(names)); });
    }
    let (mut src, mut size) = (Source::File(j.path.clone()), j.size);
    if j.is_dir {
        // isi folder bisa berubah selama menunggu giliran: pakai keadaan sekarang
        match folder::scan(&j.path, &j.name) {
            Ok(p) => {
                size = p.total;
                st().update_msg(&j.mid, |m| {
                    m.insert("size".into(), json!(size));
                    m.insert("folder".into(), json!(p.files));
                });
                src = Source::Folder(Arc::new(p));
            }
            Err(e) => return st().set_status(&j.mid, "failed", Some(e.to_string())),
        }
    }
    st().update_active(&j.mid, "sending");
    deliver(&j.mid, &j.target, targets, &src, size, &j.name, &j.mime, j.ts);
}

/// Kirim file langsung dari disk (drop, tombol +, Ctrl+V dari Explorer).
/// Semua file langsung tampil di percakapan dengan status "menunggu".
pub fn send_paths(target: String, paths: Vec<PathBuf>) {
    thread::spawn(move || {
        for path in paths {
            let Ok(meta) = fs::metadata(&path) else { continue };
            let is_dir = meta.is_dir();
            if !is_dir && !meta.is_file() {
                continue;
            }
            // tanpa nama = seluruh drive, mis. "E:\\"
            let name = safe_name(&path.file_name().map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("Drive {}", path.to_string_lossy().chars().next().unwrap_or('?'))));
            let mime = if is_dir { DIR_MIME.into() } else { mime_of(&name) };
            let mut size = meta.len();
            let mid = new_id();
            let ts = now_ms();
            let mut m = json!({"id": mid, "peer": target, "dir": "out", "type": "file", "name": name,
                               "size": size, "mime": mime, "ts": ts, "status": "waiting",
                               "path": path.to_string_lossy()});
            if is_dir {
                match folder::scan(&path, &name) {
                    Ok(p) => {
                        size = p.total;
                        m["folder"] = json!(p.files);
                        m["size"] = json!(size);
                    }
                    Err(e) => {
                        crate::log!("folder {name}: {e}");
                        m["folder"] = json!(0);
                        m["status"] = json!("failed");
                        m["error"] = json!(e.to_string());
                        st().add_msg(m);
                        continue;
                    }
                }
            }
            if crate::phone::is_phone(&target) {
                // HP mengambil file ini sendiri lewat browser
                m["status"] = json!("sent");
                st().add_msg(m);
                continue;
            }
            st().add_msg(m);
            enqueue(Job { mid, target: target.clone(), path, is_dir, size, name, mime, ts, temp: false });
        }
    });
}

/// Upload dari jendela (gambar yang di-paste, atau mode cadangan Edge): simpan dulu ke disk,
/// lalu dikirim dengan cara yang sama (bisa dilanjutkan bila putus).
pub fn api_send_file(req: &mut Request) {
    let target = req.query.get("peer").cloned().unwrap_or_default();
    let name = safe_name(req.query.get("name").map(|s| s.as_str()).unwrap_or("file"));
    let mime = req.query.get("mime").cloned().filter(|m| !m.is_empty()).unwrap_or_else(|| "application/octet-stream".into());
    let length = req.content_length();
    let targets = targets_for(&target);
    let mid = new_id();
    let ts = now_ms();
    let sent_dir = crate::env().data_dir.join("sent");
    let _ = fs::create_dir_all(&sent_dir);
    let path = sent_dir.join(format!("{mid}_{name}"));
    let to_phone = crate::phone::is_phone(&target);
    let keep = to_phone || (mime.starts_with("image/") && length <= 30 * 1024 * 1024);
    let mut m = json!({"id": mid, "peer": target, "dir": "out", "type": "file", "name": name, "size": length,
                       "mime": mime, "ts": ts, "status": "sending"});
    if keep {
        m["path"] = json!(path.to_string_lossy());
    }
    if target == ALL {
        if targets.is_empty() {
            return req.fail(409, &t0("no_online"));
        }
        m["targets"] = json!(targets.iter().map(|p| st().label(&p.id)).collect::<Vec<_>>());
    }
    st().add_msg(m);
    let saved: std::io::Result<()> = (|| {
        let mut f = File::create(&path)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = req.read_body(&mut buf)?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
        }
        Ok(())
    })();
    if let Err(e) = saved {
        let _ = fs::remove_file(&path);
        let msg = format!("{}: {e}", t0("upload_cut"));
        if !cancel::is_cancelled(&mid) {
            st().set_status(&mid, "failed", Some(msg.clone()));
        }
        req.close = true;
        return req.send_json_code(502, &json!({"ok": false, "error": msg}));
    }
    req.send_json(json!({"ok": true, "id": mid}));
    if to_phone {
        st().update_active(&mid, "sent");
        return;
    }
    st().update_active(&mid, "waiting");
    enqueue(Job { mid, target, path, is_dir: false, size: length, name, mime, ts, temp: !keep });
}

pub fn send_text(target: String, text: String) -> Result<String, String> {
    let targets = targets_for(&target);
    if target == ALL && targets.is_empty() {
        return Err(t0("no_online"));
    }
    let mid = new_id();
    let ts = now_ms();
    let mut m = json!({"id": mid, "peer": target, "dir": "out", "type": "text", "text": text, "ts": ts,
                       "status": "sending"});
    if crate::phone::is_phone(&target) {
        m["status"] = json!("sent");
        st().add_msg(m);
        return Ok(mid);
    }
    if target == ALL {
        m["targets"] = json!(targets.iter().map(|p| st().label(&p.id)).collect::<Vec<_>>());
    }
    st().add_msg(m);
    let id = mid.clone();
    thread::spawn(move || {
        let body = json!({"id": mid, "text": text, "ts": ts});
        let results: Vec<(String, Option<String>)> = thread::scope(|sc| {
            let hs: Vec<_> = targets.iter().map(|p| {
                let body = &body;
                sc.spawn(move || (st().label(&p.id), peer_json(&p.ip, p.port, p.enc, "POST", "/peer/text", Some(body), 15).err()))
            }).collect();
            hs.into_iter().map(|h| h.join().unwrap_or(("?".into(), Some("panic".into())))).collect()
        });
        if target == ALL {
            finish_broadcast(&mid, &results);
        } else {
            let err = results.first().map(|r| r.1.clone()).unwrap_or(Some(t0("offline")));
            if let Some(e) = &err {
                crate::log!("text to {} failed: {e}", st().label(&target));
            }
            st().set_status(&mid, if err.is_none() { "sent" } else { "failed" }, err);
        }
    });
    Ok(id)
}

// ---------------------------------------------------------------- terima
fn sender(req: &Request) -> String {
    let pid = req.header("X-From").to_string();
    let name = net::unquote(req.header("X-From-Name"));
    let name = if name.is_empty() { "?".to_string() } else { name };
    let ip = req.client.to_string();
    let host = net::unquote(req.header("X-From-Host"));
    // datang lewat kanal terenkripsi = pengirim mendukung enkripsi
    let enc = req.secure.then_some(true);
    let known = st().peer(&pid).map(|p| (p.port, p.manual, p.host));
    match known {
        Some((port, manual, old_host)) => {
            let host = if host.is_empty() { old_host } else { host };
            st().touch_peer(&pid, &name, &host, &ip, port, manual, enc)
        }
        None => st().touch_peer(&pid, &name, &host, &ip, crate::env().http_port, false, enc),
    };
    pid
}

pub fn peer_text(req: &mut Request) {
    let b = req.json();
    let pid = sender(req);
    if let Some((code, msg)) = crate::guard::admit(&pid) {
        return req.fail(code, &msg);
    }
    if let Some((code, msg)) = crate::guard::ask(&pid, &t0("ask_text"), Duration::from_secs(12)) {
        return req.fail(code, &msg);
    }
    let text = b["text"].as_str().unwrap_or("").to_string();
    let id = b["id"].as_str().map(String::from).unwrap_or_else(new_id);
    st().add_msg(json!({"id": id, "peer": pid, "dir": "in", "type": "text", "text": text, "ts": now_ms(),
                        "status": "received"}));
    req.send_json(json!({"ok": true}));
    crate::window::notify_incoming(&pid, &text);
    crate::window::maybe_open();
}

fn unpack_dir(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.landrop-unpack", path.display()))
}

/// LanDrop berhenti (listrik mati, ditutup) saat membongkar. Isinya sudah sampai utuh dan pengirim
/// mungkin sudah melihat "Terkirim", jadi ZIP-nya disimpan.
pub fn rescue_unpack(m: &mut Value) -> bool {
    let Some(path) = m["path"].as_str().map(PathBuf::from).filter(|_| m["dir"] == "in" && m["folder"].is_number()) else {
        return false;
    };
    let (d, part) = (unpack_dir(&path), part_of(&path));
    if !d.is_dir() {
        return false;
    }
    let _ = fs::remove_dir_all(d);
    if let Some(o) = m.as_object_mut() {
        o.remove("unpacking");
    }
    if fs::metadata(&part).map(|x| x.len()).ok() == m["size"].as_u64() {
        if let Ok(zip) = keep_zip(&part, &path) {
            as_zip(m, &zip);
            m["status"] = json!("received");
            m["error"] = Value::Null;
        }
    }
    true
}

fn keep_zip(part: &Path, path: &Path) -> std::io::Result<PathBuf> {
    let name = format!("{}.zip", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let zip = unique_path(path.parent().unwrap_or(Path::new(".")), &name, false);
    fs::rename(part, &zip)?;
    Ok(zip)
}

fn as_zip(m: &mut Value, zip: &Path) {
    if let Some(o) = m.as_object_mut() {
        o.remove("unpacking");
        o.remove("folder");
    }
    m["name"] = json!(zip.file_name().map(|n| n.to_string_lossy().into_owned()));
    m["path"] = json!(zip.to_string_lossy());
    m["mime"] = json!("application/zip");
    m["note"] = json!("zip");
}

/// Folder sudah sampai utuh sebagai ZIP: bongkar jadi folder. Kalau tidak bisa (disk penuh, nama yang
/// tidak boleh), ZIP-nya disimpan supaya isinya tidak hilang.
fn finish_folder(m: &Value, pid: &str, part: &Path, path: &Path) -> std::io::Result<()> {
    let id = m["id"].as_str().unwrap_or("");
    let total = m["size"].as_u64().unwrap_or(0);
    let tmp = unpack_dir(path);
    let _ = fs::remove_dir_all(&tmp);
    st().update_msg(id, |m| {
        m.insert("status".into(), json!("receiving"));
        m.insert("unpacking".into(), json!(true));
    });
    let (t0_, mut last) = (Instant::now(), Instant::now());
    let mut res = folder::unpack(part, &tmp, &mut |done| {
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            st().emit("progress", json!({"id": id, "done": done, "total": total, "speed": done as f64 / t0_.elapsed().as_secs_f64().max(0.001)}));
        }
        !cancel::is_cancelled(id)
    });
    let mut to = path.to_path_buf();
    if res.is_ok() && !cancel::is_cancelled(id) {
        if to.exists() {
            // nama ini baru saja dipakai orang lain
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            to = unique_path(path.parent().unwrap_or(Path::new(".")), &name, true);
        }
        // antivirus kadang masih memegang file yang baru ditulis
        for i in 0..20 {
            res = fs::rename(&tmp, &to);
            if res.is_ok() || i == 19 {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
    if cancel::is_cancelled(id) {
        let _ = fs::remove_dir_all(&tmp);
        if res.is_ok() && to.exists() {
            let _ = fs::remove_dir_all(&to);
        }
        let _ = fs::remove_file(part);
        return Err(std::io::Error::other(t0("cancelled")));
    }
    match res {
        Ok(()) => {
            let _ = fs::remove_file(part);
            st().update_msg(id, |m| {
                m.remove("unpacking");
                m.insert("name".into(), json!(to.file_name().map(|n| n.to_string_lossy().into_owned())));
                m.insert("path".into(), json!(to.to_string_lossy()));
            });
        }
        Err(e) => {
            crate::log!("folder from {}: kept as zip: {e}", st().label(pid));
            let _ = fs::remove_dir_all(&tmp);
            let zip = keep_zip(part, path)?;
            st().update_msg(id, |o| {
                let mut m = Value::Object(std::mem::take(o));
                as_zip(&mut m, &zip);
                if let Value::Object(x) = m {
                    *o = x;
                }
            });
        }
    }
    Ok(())
}

pub fn finish_received(m: &Value, pid: &str, part: &Path, path: &Path) -> std::io::Result<()> {
    let id = m["id"].as_str().unwrap_or("");
    if m["folder"].is_number() {
        finish_folder(m, pid, part, path)?;
    } else {
        fs::rename(part, path)?;
    }
    st().set_status(id, "received", None);
    let mb = format!("{:.1}", m["size"].as_f64().unwrap_or(0.0) / 1048576.0);
    let name = m["name"].as_str().unwrap_or("");
    crate::window::notify_incoming(pid, &t("file_received", &[("name", name), ("mb", &mb)]));
    Ok(())
}

/// Terima file. Pengirim baru mengirim X-Offset (lanjutkan transfer yang putus) dan X-Verify
/// (file baru disimpan setelah checksum dicocokkan lewat /peer/file-done).
pub fn peer_file(req: &mut Request) {
    req.close = true;
    let pid = sender(req);
    let name = safe_name(&net::unquote(req.header("X-Name")));
    let mime = Some(req.header("X-Mime").to_string()).filter(|m| !m.is_empty())
        .unwrap_or_else(|| "application/octet-stream".into());
    // folder: isinya ZIP, dibongkar setelah checksum cocok
    let dir_name = net::unquote(req.header("X-Folder"));
    let dir_files = (!dir_name.is_empty()).then(|| req.header("X-Folder-Files").parse::<u64>().unwrap_or(0));
    let name = if dir_files.is_some() { safe_name(&dir_name) } else { name };
    let length = req.content_length();
    let offset: u64 = req.header("X-Offset").parse().unwrap_or(0);
    let total: u64 = req.header("X-Total").parse().unwrap_or(offset + length);
    let verify = req.header("X-Verify") == "1";
    if cancel::is_cancelled(req.header("X-Msg-Id")) || st().find_msg(req.header("X-Msg-Id")).is_some_and(|m| m["status"] == "cancelled") {
        return req.fail(410, &t0("cancelled_peer"));
    }
    let mid = Some(req.header("X-Msg-Id").to_string()).filter(|s| !s.is_empty()).unwrap_or_else(new_id);
    let old = if verify { st().find_msg(&mid) } else { None }.filter(|m| {
        m["dir"] == "in" && m["peer"] == pid.as_str() && m["path"].is_string() && m["status"] != "received"
    });
    let path: PathBuf;
    if offset > 0 {
        let Some(o) = &old else {
            crate::log!("resume from {} refused: unknown transfer", st().label(&pid));
            return req.fail(409, &t0("resume_bad"));
        };
        path = PathBuf::from(o["path"].as_str().unwrap_or(""));
        if fs::metadata(part_of(&path)).map(|m| m.len()).unwrap_or(u64::MAX) != offset {
            return req.fail(409, &t0("resume_bad"));
        }
        st().set_status(&mid, "receiving", None);
    } else if let Some(o) = &old {
        path = PathBuf::from(o["path"].as_str().unwrap_or(""));
        st().update_msg(&mid, |m| {
            m.insert("status".into(), json!("receiving"));
            m.insert("error".into(), Value::Null);
            m.insert("size".into(), json!(total));
        });
    } else {
        if let Some((code, msg)) = crate::guard::admit(&pid) {
            return req.fail(code, &msg);
        }
        if let Some((code, msg)) = crate::guard::ask(&pid, &name, Duration::from_secs(12)) {
            return req.fail(code, &msg);
        }
        let folder = PathBuf::from(st().cfg().save_dir);
        let _ = fs::create_dir_all(&folder);
        path = reserve_path(&folder, &name, dir_files.is_some());
        let mut m = json!({"id": mid, "peer": pid, "dir": "in", "type": "file",
                            "name": path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name),
                            "size": total, "mime": mime, "ts": now_ms(), "status": "receiving",
                            "path": path.to_string_lossy()});
        if let Some(n) = dir_files {
            m["folder"] = json!(n);
            m["mime"] = json!(DIR_MIME);
        }
        st().add_msg(m);
        crate::window::maybe_open();
    }
    let part = part_of(&path);
    let mut hasher = verify.then(Sha256::new);
    let res: std::io::Result<()> = (|| {
        if let (Some(h), true) = (hasher.as_mut(), offset > 0) {
            hash_prefix(&mut File::open(&part)?, offset, h)?;
        }
        let mut f = if offset > 0 { OpenOptions::new().append(true).open(&part)? } else { File::create(&part)? };
        let mut buf = vec![0u8; CHUNK];
        let (mut done, t0, mut last) = (offset, Instant::now(), Instant::now() - Duration::from_secs(1));
        while done < total {
            let want = ((total - done).min(CHUNK as u64)) as usize;
            let n = req.read_body(&mut buf[..want]).map_err(|_| std::io::Error::other(t0_conn()))?;
            if n == 0 {
                return Err(std::io::Error::other(t0_conn()));
            }
            if cancel::is_cancelled(&mid) {
                return Err(std::io::Error::other("cancelled"));
            }
            f.write_all(&buf[..n])?;
            if let Some(h) = hasher.as_mut() {
                h.update(&buf[..n]);
            }
            done += n as u64;
            if last.elapsed() > Duration::from_millis(250) {
                last = Instant::now();
                let speed = (done - offset) as f64 / t0.elapsed().as_secs_f64().max(0.001);
                st().emit("progress", json!({"id": mid, "done": done, "total": total, "speed": speed}));
            }
        }
        f.flush()?;
        Ok(())
    })();
    if cancel::is_cancelled(&mid) {
        let _ = fs::remove_file(&part);
        crate::log!("receive from {}: cancelled", st().label(&pid));
        return req.fail(410, &t0("cancelled_peer"));
    }
    match res {
        Ok(()) => {
            if let Some(h) = hasher.take() {
                // tunggu konfirmasi checksum dari pengirim
                return req.send_json(json!({"ok": true, "sha256": h.hex()}));
            }
            let m = st().find_msg(&mid).unwrap_or(Value::Null);
            match finish_received(&m, &pid, &part, &path) {
                Ok(()) => req.send_json(json!({"ok": true})),
                Err(e) => req.fail(500, &e.to_string()),
            }
        }
        Err(e) => {
            crate::log!("receive from {} ({}) stopped: {e}{}", st().label(&pid), req.client,
                        if verify { " (sender can resume)" } else { "" });
            if !verify {
                let _ = fs::remove_file(&part); // pengirim lama tidak bisa melanjutkan
            }
            st().set_status(&mid, "failed", Some(e.to_string()));
            if cancel::is_cancelled(&mid) {
                // Batal ditekan tepat saat koneksi putus
                let _ = fs::remove_file(&part);
                st().set_status(&mid, "cancelled", None);
            }
            req.fail(500, &e.to_string());
        }
    }
}

fn t0_conn() -> String {
    t0("conn_cut")
}

/// Membongkar bisa lama, sedangkan pengirim hanya menunggu 30 detik: kerjakan di thread sendiri dan
/// jawab "ok" setelah selesai atau setelah 20 detik (isinya toh sudah sampai utuh).
fn folder_done(m: Value, pid: &str, part: PathBuf, path: PathBuf) -> Result<(), String> {
    static WORK: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());
    let id = m["id"].as_str().unwrap_or("").to_string();
    let work = || WORK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = work();
    if !g.contains_key(&id) {
        if !part.exists() {
            return Err("not found".into());
        }
        g.insert(id.clone(), None);
        let (id, pid) = (id.clone(), pid.to_string());
        thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finish_received(&m, &pid, &part, &path)));
            let err = match r {
                Ok(Ok(())) => String::new(),
                Ok(Err(e)) => e.to_string(),
                Err(_) => "panic".into(),
            };
            if !err.is_empty() {
                st().update_msg(&id, |m| { m.remove("unpacking"); });
                st().set_status(&id, "failed", Some(err.clone()));
            }
            WORK.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Some(err));
        });
    }
    drop(g);
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(Some(e)) = work().get(&id) {
            return if e.is_empty() { Ok(()) } else { Err(e.clone()) };
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub fn peer_file_done(req: &mut Request) {
    let b = req.json();
    let pid = sender(req);
    let id = b["id"].as_str().unwrap_or("");
    let Some(m) = st().find_msg(id).filter(|m| m["dir"] == "in" && m["peer"] == pid.as_str() && m["path"].is_string()) else {
        return req.fail(404, "not found");
    };
    let path = PathBuf::from(m["path"].as_str().unwrap_or(""));
    let part = part_of(&path);
    if cancel::is_cancelled(id) {
        let _ = fs::remove_file(&part);
        return req.fail(410, &t0("cancelled_peer"));
    }
    if m["status"] == "received" {
        return req.send_json(json!({"ok": true})); // sudah selesai, jawaban sebelumnya hilang di jalan
    }
    if m["folder"].is_number() && b["ok"].as_bool().unwrap_or(false) {
        return match folder_done(m, &pid, part, path) {
            Ok(()) => req.send_json(json!({"ok": true})),
            Err(e) => req.fail(500, &e),
        };
    }
    if !part.exists() {
        return req.fail(404, "not found");
    }
    if b["ok"].as_bool().unwrap_or(false) {
        if let Err(e) = finish_received(&m, &pid, &part, &path) {
            return req.fail(500, &e.to_string());
        }
    } else {
        let _ = fs::remove_file(&part);
        crate::log!("receive from {}: checksum mismatch, file discarded", st().label(&pid));
        st().set_status(id, "failed", Some(t0("checksum_bad")));
    }
    req.send_json(json!({"ok": true}));
}

pub fn peer_file_offset(req: &mut Request) {
    let pid = req.header("X-From").to_string();
    let id = req.query.get("id").cloned().unwrap_or_default();
    if let Some(m) = st().find_msg(&id).filter(|m| m["status"] == "cancelled" && m["peer"] == pid.as_str()) {
        // offset = ukuran penuh: pengirim lama lalu mengirim badan kosong dan pasti membaca jawaban 410
        return req.send_json(json!({"offset": m["size"], "cancelled": true}));
    }
    let off = st().find_msg(&id)
        .filter(|m| m["dir"] == "in" && m["peer"] == pid.as_str() && m["path"].is_string() && m["status"] != "received")
        .and_then(|m| fs::metadata(part_of(Path::new(m["path"].as_str().unwrap_or("")))).ok())
        .map(|md| md.len())
        .unwrap_or(0);
    req.send_json(json!({"offset": off}));
}
