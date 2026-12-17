//! Log kecil di %APPDATA%\LanDrop\landrop.log: mulai/berhenti, perangkat online/offline,
//! koneksi gagal, percobaan ulang, error terima & enkripsi. Maks. ~1 MB (+ satu file lama).
//! Tidak mencatat isi pesan atau nama file, hanya jenis kejadian dan perangkatnya.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX: u64 = 1024 * 1024;
static LOCK: Mutex<()> = Mutex::new(());

pub fn path() -> PathBuf {
    crate::env().data_dir.join("landrop.log")
}

fn now() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn write(line: &str) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    if fs::metadata(&p).map(|m| m.len() > MAX).unwrap_or(false) {
        let _ = fs::rename(&p, p.with_file_name("landrop.old.log"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{} {line}", now());
    }
}

/// Catat panic (thread mana pun) sebelum thread itu berhenti.
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        write(&format!("PANIC {msg}{at}"));
        prev(info);
    }));
}

#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log::write(&format!($($a)*)) };
}
