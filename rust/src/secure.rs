//! Kanal terenkripsi antar laptop, di bawah HTTP (protokol di atasnya tidak berubah).
//!
//! Jabat tangan: klien kirim "LDS1" + kunci publik X25519 sementara; server balas "LDS1" + kuncinya.
//! Kunci sesi = HKDF-SHA256(rahasia X25519, salt = SHA-256("landrop-enc:" + pairing key)),
//! satu kunci AES-256-GCM per arah. Tanpa pairing key yang sama, kunci tidak cocok dan koneksi gagal,
//! jadi orang lain di jaringan tidak bisa membaca isi atau menyamar (jika pairing key diisi).
//! Data dikirim per frame: [panjang u32 BE][ciphertext + tag 16 byte], nonce = penghitung per arah.

use ring::{aead, agreement, digest, hkdf, rand};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const MAGIC: &[u8; 4] = b"LDS1";
const MAX_FRAME: usize = 1024 * 1024;
const TAG: usize = 16;

struct Half {
    key: aead::LessSafeKey,
    n: u64,
}

impl Half {
    fn nonce(&mut self) -> io::Result<aead::Nonce> {
        let mut b = [0u8; 12];
        b[4..].copy_from_slice(&self.n.to_be_bytes());
        self.n = self.n.checked_add(1).ok_or_else(|| io::Error::other("nonce"))?;
        Ok(aead::Nonce::assume_unique_for_key(b))
    }
}

pub struct SecureWriter<W: Write> {
    inner: W,
    half: Half,
    buf: Vec<u8>,
}

impl<W: Write> Write for SecureWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let n = data.len().min(MAX_FRAME);
        let len = ((n + TAG) as u32).to_be_bytes();
        self.buf.clear();
        self.buf.extend_from_slice(&len);
        self.buf.extend_from_slice(&data[..n]);
        let nonce = self.half.nonce()?;
        let mut body = self.buf.split_off(4);
        self.half.key.seal_in_place_append_tag(nonce, aead::Aad::from(len), &mut body)
            .map_err(|_| io::Error::other("seal"))?;
        self.buf.extend_from_slice(&body);
        self.inner.write_all(&self.buf)?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub struct SecureReader<R: Read> {
    inner: R,
    half: Half,
    buf: Vec<u8>,
    start: usize,
    end: usize,
}

impl<R: Read> Read for SecureReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.start == self.end {
            let mut len = [0u8; 4];
            // EOF tepat di batas frame = koneksi ditutup dengan normal
            let mut got = 0;
            while got < 4 {
                let n = self.inner.read(&mut len[got..])?;
                if n == 0 {
                    return if got == 0 { Ok(0) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
                }
                got += n;
            }
            let n = u32::from_be_bytes(len) as usize;
            if !(TAG..=MAX_FRAME + TAG).contains(&n) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "frame"));
            }
            self.buf.resize(n, 0);
            self.inner.read_exact(&mut self.buf)?;
            let nonce = self.half.nonce()?;
            let plain = self.half.key.open_in_place(nonce, aead::Aad::from(len), &mut self.buf)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "decrypt failed (different pairing key?)"))?;
            self.start = 0;
            self.end = plain.len();
        }
        let k = out.len().min(self.end - self.start);
        out[..k].copy_from_slice(&self.buf[self.start..self.start + k]);
        self.start += k;
        Ok(k)
    }
}

fn salt() -> Vec<u8> {
    let key = crate::state::st().cfg().key;
    digest::digest(&digest::SHA256, format!("landrop-enc:{key}").as_bytes()).as_ref().to_vec()
}

fn half(prk: &hkdf::Prk, dir: &[u8], cpub: &[u8], spub: &[u8]) -> io::Result<Half> {
    let info = [b"landrop v1 ".as_slice(), dir, cpub, spub];
    let okm = prk.expand(&info, &aead::AES_256_GCM).map_err(|_| io::Error::other("hkdf"))?;
    Ok(Half { key: aead::LessSafeKey::new(aead::UnboundKey::from(okm)), n: 0 })
}

fn derive(mine: agreement::EphemeralPrivateKey, theirs: &[u8]) -> io::Result<hkdf::Prk> {
    let peer = agreement::UnparsedPublicKey::new(&agreement::X25519, theirs);
    let s = salt();
    agreement::agree_ephemeral(mine, &peer, |shared| hkdf::Salt::new(hkdf::HKDF_SHA256, &s).extract(shared))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "key exchange"))
}

fn keypair() -> io::Result<(agreement::EphemeralPrivateKey, Vec<u8>)> {
    let rng = rand::SystemRandom::new();
    let k = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &rng).map_err(|_| io::Error::other("rng"))?;
    let p = k.compute_public_key().map_err(|_| io::Error::other("pub"))?.as_ref().to_vec();
    Ok((k, p))
}

fn read_hello(s: &mut TcpStream) -> io::Result<[u8; 32]> {
    let mut b = [0u8; 36];
    s.read_exact(&mut b)?;
    if &b[..4] != MAGIC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not LanDrop encryption"));
    }
    Ok(b[4..].try_into().unwrap())
}

pub type Pair = (SecureReader<TcpStream>, SecureWriter<TcpStream>);

fn pair(s: &TcpStream, rx: Half, tx: Half) -> io::Result<Pair> {
    Ok((SecureReader { inner: s.try_clone()?, half: rx, buf: Vec::new(), start: 0, end: 0 },
        SecureWriter { inner: s.try_clone()?, half: tx, buf: Vec::new() }))
}

/// Sisi pengirim (klien).
pub fn client(s: &mut TcpStream) -> io::Result<Pair> {
    let (k, cpub) = keypair()?;
    let mut hello = MAGIC.to_vec();
    hello.extend_from_slice(&cpub);
    s.write_all(&hello)?;
    let spub = read_hello(s)?;
    let prk = derive(k, &spub)?;
    pair(s, half(&prk, b"s2c", &cpub, &spub)?, half(&prk, b"c2s", &cpub, &spub)?)
}

/// Sisi penerima (server), dipanggil setelah 4 byte pertama terlihat "LDS1".
pub fn server(s: &mut TcpStream) -> io::Result<Pair> {
    let cpub = read_hello(s)?;
    let (k, spub) = keypair()?;
    let mut hello = MAGIC.to_vec();
    hello.extend_from_slice(&spub);
    s.write_all(&hello)?;
    let prk = derive(k, &cpub)?;
    pair(s, half(&prk, b"c2s", &cpub, &spub)?, half(&prk, b"s2c", &cpub, &spub)?)
}

/// Apakah koneksi masuk memakai enkripsi? Intip 4 byte pertama tanpa mengambilnya.
pub fn is_secure(s: &TcpStream) -> bool {
    let mut b = [0u8; 4];
    for _ in 0..200 {
        match s.peek(&mut b) {
            Ok(n) if n >= 4 => return &b == MAGIC,
            Ok(0) | Err(_) => return false,
            Ok(n) if b[..n] != MAGIC[..n] => return false,
            Ok(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    false
}
