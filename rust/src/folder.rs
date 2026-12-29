//! Kirim & terima folder. Di jaringan, folder adalah satu ZIP tanpa kompresi yang dibuat sambil
//! dikirim (ukurannya sudah pasti sejak awal, jadi progres, lanjut setelah putus, dan SHA-256 sama
//! seperti file biasa). LanDrop 2.8+ membongkarnya; penerima lain menyimpan "Nama.zip".

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BIG: u64 = 0xFFFF_FFFF;

struct Entry {
    path: PathBuf,
    name: String, // relatif, dengan '/', diawali nama folder; folder diakhiri '/'
    size: u64,
    mtime: u32,
    dir: bool,
}

/// Isi folder saat dipindai. Dari rencana yang sama selalu keluar byte yang sama.
pub struct Plan {
    entries: Vec<Entry>,
    pub files: usize,
    pub total: u64, // ukuran ZIP
    zone: i64,      // selisih waktu lokal (detik), untuk jam di ZIP
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::other(msg.into())
}

pub fn scan(root: &Path, name: &str) -> io::Result<Plan> {
    let mut entries = vec![];
    walk(root, &format!("{name}/"), &mut entries)?;
    let files = entries.iter().filter(|e| !e.dir).count();
    let mut p = Plan { entries, files, total: 0, zone: zone() };
    let (mut off, mut cd) = (0u64, 0u64);
    for e in &p.entries {
        cd += p.central(e, 0, off).len() as u64;
        off += p.local(e).len() as u64 + e.size + tail(e, 0).len() as u64;
    }
    p.total = off + cd + p.end(off, cd).len() as u64;
    Ok(p)
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<Entry>) -> io::Result<()> {
    let named = |p: &Path, e: io::Error| bad(format!("{}: {e}", p.display()));
    let meta = fs::metadata(dir).map_err(|e| named(dir, e))?;
    out.push(Entry { path: dir.into(), name: prefix.into(), size: 0, mtime: mtime(&meta), dir: true });
    let mut items: Vec<_> = fs::read_dir(dir).and_then(|r| r.collect::<io::Result<Vec<_>>>()).map_err(|e| named(dir, e))?;
    items.sort_by_key(|i| i.file_name());
    for i in items {
        let path = i.path();
        let meta = i.metadata().map_err(|e| named(&path, e))?;
        if meta.file_type().is_symlink() {
            continue; // symlink/junction bisa menunjuk ke luar folder atau berputar
        }
        let Some(name) = i.file_name().to_str().map(|n| format!("{prefix}{n}")) else {
            return Err(bad(format!("{}: name", path.display())));
        };
        if name.len() > 0xFFF0 {
            return Err(bad(format!("{}: name too long", path.display())));
        }
        if meta.is_dir() {
            walk(&path, &format!("{name}/"), out)?;
        } else {
            File::open(&path).map_err(|e| named(&path, e))?; // lebih baik gagal sekarang daripada di tengah jalan
            out.push(Entry { path, name, size: meta.len(), mtime: mtime(&meta), dir: false });
        }
    }
    Ok(())
}

fn mtime(m: &fs::Metadata) -> u32 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs().min(u32::MAX as u64) as u32).unwrap_or(0)
}

/// Selisih jam lokal terhadap UTC, dibulatkan ke 15 menit.
fn zone() -> i64 {
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (l, u) = unsafe {
        let (mut l, mut u) = (std::mem::zeroed(), std::mem::zeroed());
        GetSystemTime(&mut u);
        GetLocalTime(&mut l);
        (l, u)
    };
    let min = |t: &windows_sys::Win32::Foundation::SYSTEMTIME| t.wHour as i64 * 60 + t.wMinute as i64;
    let mut d = min(&l) - min(&u);
    if l.wDay != u.wDay {
        d += if d < 0 { 1440 } else { -1440 };
    }
    (d as f64 / 15.0).round() as i64 * 900
}

/// Tanggal & jam format DOS (sejak 1980, ketelitian 2 detik).
fn dos(t: i64) -> (u16, u16) {
    let (days, s) = (t.div_euclid(86400), t.rem_euclid(86400));
    // hari sejak 1970 -> tanggal (algoritma civil_from_days)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    if y < 1980 {
        return (0, 0x21);
    }
    ((s / 3600 * 2048 + s % 3600 / 60 * 32 + s % 60 / 2) as u16, (((y - 1980).min(127)) * 512 + m * 32 + d) as u16)
}

macro_rules! le {
    ($v:ident $(, $x:expr)*) => { $( $v.extend_from_slice(&$x.to_le_bytes()); )* };
}

fn stamp(v: &mut Vec<u8>, e: &Entry) {
    le!(v, 0x5455u16, 5u16);
    v.push(1);
    le!(v, e.mtime);
}

fn flags(e: &Entry) -> u16 {
    if e.dir { 0x0800 } else { 0x0808 } // nama UTF-8; CRC menyusul setelah isi file
}

fn tail(e: &Entry, crc: u32) -> Vec<u8> {
    let mut v = vec![];
    if !e.dir {
        le!(v, 0x0807_4b50u32, crc);
        if e.size >= BIG {
            le!(v, e.size, e.size);
        } else {
            le!(v, e.size as u32, e.size as u32);
        }
    }
    v
}

impl Plan {
    fn local(&self, e: &Entry) -> Vec<u8> {
        let mut v = vec![];
        let (time, date) = dos(e.mtime as i64 + self.zone);
        let (big, s) = (e.size >= BIG, e.size.min(BIG) as u32);
        le!(v, 0x0403_4b50u32, if big { 45u16 } else { 20 }, flags(e), 0u16, time, date, 0u32, s, s,
            e.name.len() as u16, if big { 29u16 } else { 9 });
        v.extend_from_slice(e.name.as_bytes());
        if big {
            le!(v, 1u16, 16u16, e.size, e.size);
        }
        stamp(&mut v, e);
        v
    }

    fn central(&self, e: &Entry, crc: u32, off: u64) -> Vec<u8> {
        let mut v = vec![];
        let (time, date) = dos(e.mtime as i64 + self.zone);
        let s = e.size.min(BIG) as u32;
        let mut x = vec![];
        if e.size >= BIG {
            le!(x, e.size, e.size);
        }
        if off >= BIG {
            le!(x, off);
        }
        let need = if x.is_empty() { 20u16 } else { 45 };
        let extra = 9 + if x.is_empty() { 0 } else { 4 + x.len() as u16 };
        le!(v, 0x0201_4b50u32, need, need, flags(e), 0u16, time, date, crc, s, s, e.name.len() as u16, extra,
            0u16, 0u16, 0u16, if e.dir { 0x10u32 } else { 0x20 }, off.min(BIG) as u32);
        v.extend_from_slice(e.name.as_bytes());
        if !x.is_empty() {
            le!(v, 1u16, x.len() as u16);
            v.extend_from_slice(&x);
        }
        stamp(&mut v, e);
        v
    }

    fn end(&self, off: u64, cd: u64) -> Vec<u8> {
        let mut v = vec![];
        let n = self.entries.len() as u64;
        if n >= 0xFFFF || off >= BIG || cd >= BIG {
            le!(v, 0x0606_4b50u32, 44u64, 45u16, 45u16, 0u32, 0u32, n, n, cd, off);
            le!(v, 0x0706_4b50u32, 0u32, off + cd, 1u32);
        }
        let k = n.min(0xFFFF) as u16;
        le!(v, 0x0605_4b50u32, 0u16, 0u16, k, k, cd.min(BIG) as u32, off.min(BIG) as u32, 0u16);
        v
    }
}

/// ZIP dari sebuah `Plan`, dibaca berurutan dari awal.
pub struct Stream {
    plan: Arc<Plan>,
    i: usize,
    buf: Vec<u8>,
    at: usize,
    file: Option<(File, u64)>, // file yang sedang dibaca, sisa byte
    crc: crc32fast::Hasher,
    cd: Vec<u8>,
    off: u64,
    start: u64,
    ended: bool,
}

impl Stream {
    pub fn new(plan: Arc<Plan>) -> Self {
        Stream { plan, i: 0, buf: vec![], at: 0, file: None, crc: crc32fast::Hasher::new(), cd: vec![], off: 0, start: 0, ended: false }
    }

    fn put(&mut self, v: Vec<u8>) {
        self.off += v.len() as u64;
        self.buf = v;
        self.at = 0;
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.at < self.buf.len() {
                let n = out.len().min(self.buf.len() - self.at);
                out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            let plan = self.plan.clone();
            if let Some((f, left)) = self.file.as_mut() {
                if *left > 0 {
                    let want = (out.len() as u64).min(*left) as usize;
                    let n = f.read(&mut out[..want])?;
                    if n == 0 {
                        return Err(bad(format!("{} became smaller", plan.entries[self.i].path.display())));
                    }
                    self.crc.update(&out[..n]);
                    *left -= n as u64;
                    self.off += n as u64;
                    return Ok(n);
                }
                self.file = None;
                let crc = std::mem::replace(&mut self.crc, crc32fast::Hasher::new()).finalize();
                let e = &plan.entries[self.i];
                self.cd.extend(plan.central(e, crc, self.start));
                self.i += 1;
                self.put(tail(e, crc));
                continue;
            }
            if let Some(e) = plan.entries.get(self.i) {
                self.start = self.off;
                if e.dir {
                    self.cd.extend(plan.central(e, 0, self.start));
                    self.i += 1;
                } else {
                    let f = File::open(&e.path).map_err(|x| bad(format!("{}: {x}", e.path.display())))?;
                    self.file = Some((f, e.size));
                }
                self.put(plan.local(e));
                continue;
            }
            if self.ended {
                return Ok(0);
            }
            self.ended = true;
            let (off, mut cd) = (self.off, std::mem::take(&mut self.cd));
            let n = cd.len() as u64;
            cd.extend(plan.end(off, n));
            self.put(cd);
        }
    }
}

// ---------------------------------------------------------------- bongkar

fn u16_(b: &[u8], i: usize) -> io::Result<u64> {
    b.get(i..i + 2).map(|x| u16::from_le_bytes(x.try_into().unwrap()) as u64).ok_or_else(|| bad("zip"))
}
fn u32_(b: &[u8], i: usize) -> io::Result<u64> {
    b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as u64).ok_or_else(|| bad("zip"))
}
fn u64_(b: &[u8], i: usize) -> io::Result<u64> {
    b.get(i..i + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| bad("zip"))
}

fn read_at(f: &mut File, at: u64, n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    f.seek(SeekFrom::Start(at))?;
    f.read_exact(&mut v)?;
    Ok(v)
}

/// Nama yang bisa menulis ke luar folder tujuan atau ke perangkat Windows ditolak, bukan "dibersihkan".
fn safe_part(p: &str) -> bool {
    let stem = p.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4);
    !p.is_empty() && !p.ends_with(['.', ' ']) && !device && !p.chars().any(|c| "<>:\"/\\|?*".contains(c) || (c as u32) < 32)
}

struct Item {
    rel: PathBuf,
    off: u64,
    size: u64,
    mtime: Option<u32>,
    dir: bool,
}

/// Daftar isi, diperiksa seluruhnya sebelum satu file pun ditulis. Hanya bentuk ZIP buatan LanDrop.
fn list(f: &mut File) -> io::Result<Vec<Item>> {
    let len = f.metadata()?.len();
    if len < 22 {
        return Err(bad("zip"));
    }
    let e = read_at(f, len - 22, 22)?;
    if u32_(&e, 0)? != 0x0605_4b50 {
        return Err(bad("zip end"));
    }
    let (mut n, mut cd, mut off) = (u16_(&e, 10)?, u32_(&e, 12)?, u32_(&e, 16)?);
    if (n == 0xFFFF || cd == BIG || off == BIG) && len >= 98 {
        let z = read_at(f, len - 98, 56)?;
        if u32_(&z, 0)? != 0x0606_4b50 {
            return Err(bad("zip64"));
        }
        (n, cd, off) = (u64_(&z, 32)?, u64_(&z, 40)?, u64_(&z, 48)?);
    }
    if off.checked_add(cd).is_none_or(|x| x > len) || cd > 2 << 30 || n > cd / 46 {
        return Err(bad("zip size"));
    }
    let b = read_at(f, off, cd as usize)?;
    let (mut out, mut i, mut sum) = (vec![], 0usize, 0u64);
    for _ in 0..n {
        if u32_(&b, i)? != 0x0201_4b50 || u16_(&b, i + 10)? != 0 {
            return Err(bad("zip entry"));
        }
        let (mut size, nl, xl) = (u32_(&b, i + 24)?, u16_(&b, i + 28)? as usize, u16_(&b, i + 30)? as usize);
        let mut at = u32_(&b, i + 42)?;
        let name = b.get(i + 46..i + 46 + nl).and_then(|x| std::str::from_utf8(x).ok()).ok_or_else(|| bad("zip name"))?;
        let x = b.get(i + 46 + nl..i + 46 + nl + xl).ok_or_else(|| bad("zip"))?;
        let (mut j, mut mtime) = (0, None);
        while j + 4 <= x.len() {
            let (id, l) = (u16_(x, j)?, u16_(x, j + 2)? as usize);
            if id == 1 {
                let mut k = j + 4;
                if size == BIG {
                    size = u64_(x, k)?;
                    k += 16;
                }
                if at == BIG {
                    at = u64_(x, k)?;
                }
            } else if id == 0x5455 && l >= 5 {
                mtime = Some(u32_(x, j + 5)? as u32);
            }
            j += 4 + l;
        }
        i += 46 + nl + xl + u16_(&b, i + 32)? as usize;
        // bagian pertama = nama folder di pengirim; di sini namanya bisa jadi "Nama (1)"
        let dir = name.ends_with('/');
        let mut parts = name.trim_end_matches('/').split('/');
        parts.next();
        let mut rel = PathBuf::new();
        for p in parts {
            if !safe_part(p) {
                return Err(bad(format!("name not allowed: {name}")));
            }
            rel.push(p);
        }
        sum = sum.saturating_add(size);
        if at >= off || sum > len || (dir && size > 0) || (!dir && rel.as_os_str().is_empty()) {
            return Err(bad("zip range"));
        }
        out.push(Item { rel, off: at, size, mtime, dir });
    }
    Ok(out)
}

/// Bongkar `zip` ke folder baru `dest`. `step(byte)` dipanggil berkala; false = berhenti.
pub fn unpack(zip: &Path, dest: &Path, step: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
    let mut f = File::open(zip)?;
    let len = f.metadata()?.len();
    let items = list(&mut f)?;
    fs::create_dir(dest)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    for it in &items {
        let to = dest.join(&it.rel);
        if it.dir {
            fs::create_dir_all(&to)?;
            continue;
        }
        if let Some(p) = to.parent() {
            fs::create_dir_all(p)?;
        }
        let h = read_at(&mut f, it.off, 30)?;
        let data = it.off + 30 + u16_(&h, 26)? + u16_(&h, 28)?;
        if u32_(&h, 0)? != 0x0403_4b50 || data.checked_add(it.size).is_none_or(|x| x > len) {
            return Err(bad("zip local"));
        }
        f.seek(SeekFrom::Start(data))?;
        let mut w = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&to)?);
        let mut left = it.size;
        while left > 0 {
            let n = f.read(&mut buf[..left.min(1 << 20) as usize])?;
            if n == 0 {
                return Err(bad("zip short"));
            }
            w.write_all(&buf[..n])?;
            left -= n as u64;
            done += n as u64;
            if !step(done) {
                return Err(bad("cancelled"));
            }
        }
        let w = w.into_inner().map_err(|e| e.into_error())?;
        if let Some(t) = it.mtime {
            let _ = w.set_modified(SystemTime::from(UNIX_EPOCH) + Duration::from_secs(t as u64));
        }
        if !step(done) {
            return Err(bad("cancelled"));
        }
    }
    Ok(())
}
