//! Update dari GitHub Releases: cek versi (cache 10 menit), unduh, cocokkan SHA-256, pasang, buka lagi.
//! EXE yang sedang jalan boleh diganti namanya di Windows, jadi versi lama sendiri yang menukar file:
//! LanDrop.exe -> LanDrop.old.exe, LanDrop.new.exe -> LanDrop.exe. Selalu ada satu EXE yang utuh.

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::i18n::{t, t0};
use crate::state::{now_ms, st};
use crate::{env, install, tray, window, VERSION};

const RELEASE_PREFIX: &str = "https://github.com/sandymind/landrop/";
static CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

/// Kode keluar `--check-start`: bukti bahwa EXE baru bisa jalan di komputer ini.
pub const START_OK: i32 = 42;
const DAY_MS: u64 = 24 * 3600 * 1000;

/// Hanya untuk uji: server rilis tiruan (alamat unduhan & halaman harus dari server yang sama).
fn test_api() -> Option<String> {
    std::env::var("LANDROP_RELEASES_API").ok()
}

fn api_url() -> String {
    test_api().unwrap_or_else(|| "https://api.github.com/repos/sandymind/landrop/releases/latest".into())
}

fn allowed(url: &str) -> bool {
    match test_api() {
        Some(a) => a.rsplit_once('/').map(|(base, _)| url.starts_with(&format!("{base}/"))).unwrap_or(false),
        None => url.starts_with(RELEASE_PREFIX),
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(8))).timeout_global(Some(timeout))
        .https_only(test_api().is_none()).tls_config(tls).build().new_agent()
}

fn parse_ver(s: &str) -> Vec<u64> {
    let v: Vec<u64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty())
        .take(3).filter_map(|x| x.parse().ok()).collect();
    if v.is_empty() { vec![0] } else { v }
}

pub fn check(force: bool) -> Result<Value, String> {
    if !force {
        if let Some((t, v)) = CACHE.lock().unwrap().as_ref() {
            if t.elapsed() < Duration::from_secs(600) {
                return Ok(decorate(v.clone()));
            }
        }
    }
    let d: Value = agent(Duration::from_secs(8)).get(&api_url())
        .header("User-Agent", &format!("LanDrop/{VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .call().map_err(|e| e.to_string())?
        .body_mut().read_json().map_err(|e| e.to_string())?;
    let tag = d["tag_name"].as_str().unwrap_or("");
    let mut page = d["html_url"].as_str().unwrap_or("").to_string();
    if !allowed(&page) {
        page = format!("{RELEASE_PREFIX}releases/latest");
    }
    let asset = d["assets"].as_array().into_iter().flatten()
        .find(|a| a["name"].as_str().unwrap_or("").to_lowercase().ends_with(".exe")
            && allowed(a["browser_download_url"].as_str().unwrap_or("")))
        .cloned().unwrap_or(Value::Null);
    let exe = asset["browser_download_url"].as_str().map(String::from).unwrap_or_else(|| page.clone());
    let sha = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64).unwrap_or("").to_lowercase();
    let latest = tag.trim_start_matches(['v', 'V']);
    let data = json!({"current": VERSION, "latest": if latest.is_empty() { "?" } else { latest },
                      "newer": parse_ver(tag) > parse_ver(VERSION), "page": page, "download": exe,
                      "sha256": sha, "size": asset["size"].as_u64().unwrap_or(0)});
    *CACHE.lock().unwrap() = Some((Instant::now(), data.clone()));
    Ok(decorate(data))
}

/// Tambahkan hal yang bisa berubah tanpa cek ulang: boleh pasang sendiri? sudah "Nanti"? sedang berjalan?
fn decorate(mut v: Value) -> Value {
    let latest = v["latest"].as_str().unwrap_or("").to_string();
    // tanpa sidik jari dari GitHub, atau dijalankan tanpa install: hanya lewat browser
    v["auto"] = json!(v["newer"] == true && install::is_installed_copy()
        && !v["sha256"].as_str().unwrap_or("").is_empty() && v["size"].as_u64().unwrap_or(0) > 0);
    v["snoozed"] = json!(recent("later", &latest));
    v["job"] = JOB.lock().unwrap().clone();
    v
}

// ---------- pengingat: "Nanti" dan balon paling sering sekali sehari per versi

fn memo_path() -> PathBuf {
    env().data_dir.join("update.json")
}

fn memo() -> Value {
    fs::read(memo_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or(json!({}))
}

fn recent(key: &str, version: &str) -> bool {
    let m = memo();
    m[key]["v"] == version && now_ms().abs_diff(m[key]["ts"].as_u64().unwrap_or(0)) < DAY_MS
}

fn remember(key: &str, version: &str) {
    let mut m = memo();
    m[key] = json!({"v": version, "ts": now_ms()});
    let _ = fs::write(memo_path(), m.to_string());
}

/// Tombol "Nanti": jangan tampilkan pemberitahuan versi ini selama sehari.
pub fn later() {
    if !BUSY.load(Ordering::SeqCst) {
        *JOB.lock().unwrap() = Value::Null; // pesan gagal sudah dibaca
    }
    let v = CACHE.lock().unwrap().as_ref().and_then(|c| c.1["latest"].as_str().map(String::from));
    if let Some(v) = v {
        remember("later", &v);
    }
}

/// LanDrop hidup terus di tray: cek 1 menit setelah start lalu tiap 12 jam.
pub fn watch() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        loop {
            match check(true) {
                Ok(v) if v["newer"] == true => {
                    let latest = v["latest"].as_str().unwrap_or("").to_string();
                    st().emit("update", v.clone());
                    if v["snoozed"] != true && !recent("told", &latest) && tray::is_ok() && !window::visible() {
                        remember("told", &latest);
                        tray::balloon(&t("upd_title", &[("v", &latest)]), &t0("upd_open"));
                    }
                }
                Ok(_) => {}
                Err(e) => crate::log!("update check failed: {e}"),
            }
            std::thread::sleep(Duration::from_secs(12 * 3600));
        }
    });
}

// ---------- unduh & pasang

static JOB: Mutex<Value> = Mutex::new(Value::Null);
static STOP: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);

fn set_job(v: Value) {
    *JOB.lock().unwrap() = v.clone();
    st().emit("update_job", v);
}

fn sibling(kind: &str) -> PathBuf {
    env().install_dir.join(format!("{}.{kind}.exe", crate::APP))
}

pub fn cancel() {
    STOP.store(true, Ordering::SeqCst);
}

/// Mulai update (tombol "Update sekarang"). Kemajuannya dikirim lewat event `update_job`.
pub fn start() -> Result<(), String> {
    let v = check(false)?;
    if v["auto"] != true {
        return Err(t0("upd_manual"));
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    STOP.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let new = sibling("new");
        match run(&v, &new) {
            Ok(()) => {} // proses ini sudah keluar
            Err(Fail::Stopped) => {
                crate::log!("update cancelled");
                set_job(Value::Null);
            }
            Err(Fail::Error(key, detail)) => {
                crate::log!("update failed: {key}: {detail}");
                set_job(json!({"state": "error", "error": t0(key)}));
            }
        }
        let _ = fs::remove_file(&new);
        BUSY.store(false, Ordering::SeqCst);
    });
    Ok(())
}

enum Fail {
    Stopped,
    Error(&'static str, String),
}

fn err(key: &'static str) -> impl Fn(std::io::Error) -> Fail {
    move |e| Fail::Error(key, e.to_string())
}

fn stopped() -> Result<(), Fail> {
    if STOP.load(Ordering::SeqCst) { Err(Fail::Stopped) } else { Ok(()) }
}

fn run(v: &Value, new: &Path) -> Result<(), Fail> {
    let latest = v["latest"].as_str().unwrap_or("?");
    crate::log!("update {VERSION} -> {latest}: downloading");
    download(v, new)?;
    // jangan memotong kiriman yang sedang jalan
    let mut said = false;
    while st().busy() {
        stopped()?;
        if !said {
            said = true;
            set_job(json!({"state": "waiting"}));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    stopped()?;
    set_job(json!({"state": "installing"}));
    starts(new)?;
    swap(new)?;
    let show = if window::is_native() && window::visible() { " --show" } else { "" };
    if let Err(e) = spawn_clean(&env().installed_exe, &format!("--updated{show}")) {
        let _ = fs::rename(&env().installed_exe, new).and_then(|_| fs::rename(sibling("old"), &env().installed_exe));
        return Err(Fail::Error("upd_install", format!("start: {e}")));
    }
    crate::log!("update {latest} installed, restarting");
    std::thread::sleep(Duration::from_millis(300)); // event terakhir sempat sampai ke jendela
    crate::quit_app()
}

/// Jalankan EXE tanpa mewariskan handle apa pun. `Command` mewariskan socket yang sedang terbuka, jadi
/// koneksinya tetap "hidup" setelah versi lama keluar dan pihak seberang menunggu tanpa jawaban.
fn spawn_clean(exe: &Path, args: &str) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    let app = crate::winutil::wide(&exe.to_string_lossy());
    let mut cmd = crate::winutil::wide(&format!("\"{}\" {args}", exe.display()));
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessW(app.as_ptr(), cmd.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0,
                          std::ptr::null(), std::ptr::null(), &si, &mut pi) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(())
}

fn download(v: &Value, to: &Path) -> Result<(), Fail> {
    let net = |e: String| Fail::Error("upd_download", e);
    let size = v["size"].as_u64().unwrap_or(0);
    set_job(json!({"state": "downloading", "done": 0, "total": size}));
    let mut r = agent(Duration::from_secs(1800)).get(v["download"].as_str().unwrap_or(""))
        .header("User-Agent", &format!("LanDrop/{VERSION}"))
        .call().map_err(|e| net(e.to_string()))?;
    let mut body = r.body_mut().as_reader();
    let mut f = fs::File::create(to).map_err(err("upd_install"))?;
    let mut hash = crate::hash::Sha256::new();
    let (mut done, mut last) = (0u64, Instant::now());
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        stopped()?;
        let n = body.read(&mut buf).map_err(|e| net(e.to_string()))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > size {
            return Err(net(format!("larger than {size} bytes")));
        }
        hash.update(&buf[..n]);
        f.write_all(&buf[..n]).map_err(err("upd_install"))?;
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            set_job(json!({"state": "downloading", "done": done, "total": size}));
        }
    }
    f.sync_all().map_err(err("upd_install"))?;
    if done != size {
        return Err(net(format!("incomplete: {done} of {size} bytes")));
    }
    let got = hash.hex();
    if got != v["sha256"].as_str().unwrap_or("") {
        return Err(Fail::Error("upd_damaged", format!("sha256 {got}")));
    }
    Ok(())
}

/// Versi baru harus bisa jalan di komputer ini (mis. tidak diblokir antivirus) sebelum yang lama diganti.
fn starts(new: &Path) -> Result<(), Fail> {
    let bad = |e: String| Fail::Error("upd_start", e);
    let mut c = Command::new(new).arg("--check-start").creation_flags(crate::winutil::NO_WINDOW)
        .spawn().map_err(|e| bad(e.to_string()))?;
    let t = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(s)) if s.code() == Some(START_OK) => return Ok(()),
            Ok(Some(s)) => return Err(bad(format!("exit {s}"))),
            Ok(None) if t.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return Err(bad("no answer".into()));
            }
        }
    }
}

fn swap(new: &Path) -> Result<(), Fail> {
    let (exe, old) = (&env().installed_exe, sibling("old"));
    let _ = fs::remove_file(&old);
    fs::rename(exe, &old).map_err(err("upd_install"))?;
    // antivirus bisa menahan file baru sebentar
    let mut last = None;
    for _ in 0..20 {
        match fs::rename(new, exe) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = fs::rename(&old, exe);
    Err(Fail::Error("upd_install", last.map(|e| e.to_string()).unwrap_or_default()))
}

/// Dipanggil versi baru (`--updated`) sebelum membuka port: tunggu versi lama benar-benar keluar.
pub fn wait_for_old() {
    for _ in 0..60 {
        if !install::instance_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(500)); // WebView2 versi lama melepas datanya
}

/// Setelah hidup: catat versi di daftar aplikasi Windows, beri tahu, dan buang sisa file update.
pub fn after_start(updated: bool) {
    if !install::is_installed_copy() {
        return;
    }
    if updated {
        install::refresh_version();
        if tray::is_ok() && !window::visible() {
            tray::balloon("LanDrop", &t("upd_done", &[("v", VERSION)]));
        }
    }
    std::thread::spawn(|| {
        for _ in 0..20 {
            if !BUSY.load(Ordering::SeqCst) {
                let _ = fs::remove_file(sibling("new"));
            }
            let old = sibling("old");
            if !old.exists() || fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

pub fn link_url(link: &str) -> Option<String> {
    let fixed = match link {
        "website" => Some("http://sandymind.my.id/"),
        "donate" => Some("https://saweria.co/sandymind"),
        "github" => Some("https://github.com/sandymind/landrop"),
        _ => None,
    };
    if let Some(u) = fixed {
        return Some(u.into());
    }
    let c = CACHE.lock().unwrap();
    let d = &c.as_ref()?.1;
    match link {
        "update" => d["download"].as_str().map(String::from),
        "release" => d["page"].as_str().map(String::from),
        _ => None,
    }
}
