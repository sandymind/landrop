//! HTTP/1.1 minimal (server & client) di atas TcpStream: cukup untuk UI lokal dan antar-perangkat,
//! dengan body yang dialirkan (streaming) sehingga file sebesar apa pun tidak dimuat ke memori.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const CHUNK: usize = 1024 * 1024;

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub client: IpAddr,
    pub reader: BufReader<Box<dyn Read + Send>>,
    pub writer: Box<dyn Write + Send>,
    /// true jika koneksi dari laptop lain memakai kanal terenkripsi (secure.rs)
    pub secure: bool,
    pub body_left: u64,
    /// koneksi tidak boleh dipakai lagi setelah respons (body tidak terbaca habis, SSE, dll)
    pub close: bool,
    pub responded: bool,
}

impl Request {
    pub fn header(&self, k: &str) -> &str {
        self.headers.get(&k.to_ascii_lowercase()).map(|s| s.as_str()).unwrap_or("")
    }

    pub fn content_length(&self) -> u64 {
        self.header("content-length").trim().parse().unwrap_or(0)
    }

    /// Baca body (maks. 16 MB) sebagai JSON; body kosong = {}.
    pub fn json(&mut self) -> Value {
        if self.body_left == 0 || self.body_left > 16 * 1024 * 1024 {
            return Value::Object(Default::default());
        }
        let mut buf = vec![0u8; self.body_left as usize];
        if self.reader.read_exact(&mut buf).is_err() {
            self.close = true;
            return Value::Object(Default::default());
        }
        self.body_left = 0;
        serde_json::from_slice(&buf).unwrap_or(Value::Object(Default::default()))
    }

    /// Baca potongan body berikutnya (maks. `buf.len()`); 0 = habis.
    pub fn read_body(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.body_left == 0 {
            return Ok(0);
        }
        let n = buf.len().min(self.body_left as usize);
        let got = self.reader.read(&mut buf[..n])?;
        if got == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
        }
        self.body_left -= got as u64;
        Ok(got)
    }

    pub fn head(&mut self, code: u16, ctype: &str, len: Option<u64>, extra: &str) -> io::Result<()> {
        self.responded = true;
        // body pendek yang tidak dipakai tetap harus dibaca: menutup koneksi dengan sisa data
        // membuat Windows mengirim RST dan jawaban ini bisa hilang di perjalanan
        if self.body_left <= 64 * 1024 {
            let mut rest = [0u8; 4096];
            while self.body_left > 0 && self.read_body(&mut rest).is_ok() {}
        }
        let mut h = format!("HTTP/1.1 {code} {}\r\nServer: LanDrop/{}\r\nContent-Type: {ctype}\r\n",
                            reason(code), crate::VERSION);
        if let Some(n) = len {
            h += &format!("Content-Length: {n}\r\n");
        } else {
            self.close = true;
        }
        if self.close || self.body_left > 0 {
            self.close = true;
            h += "Connection: close\r\n";
        }
        h += extra;
        h += "\r\n";
        self.writer.write_all(h.as_bytes())
    }

    pub fn send_bytes(&mut self, code: u16, ctype: &str, data: &[u8], extra: &str) {
        if self.head(code, ctype, Some(data.len() as u64), extra).is_ok() {
            let _ = self.writer.write_all(data);
        }
    }

    pub fn send_json_code(&mut self, code: u16, v: &Value) {
        self.send_bytes(code, "application/json; charset=utf-8", v.to_string().as_bytes(),
                        "Cache-Control: no-store\r\n");
    }

    pub fn send_json(&mut self, v: Value) {
        self.send_json_code(200, &v);
    }

    pub fn fail(&mut self, code: u16, text: &str) {
        self.close = true;
        self.send_json_code(code, &serde_json::json!({"error": text}));
    }
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "Status",
    }
}

/// Baca baris-baris header sampai baris kosong.
fn read_head<R: BufRead>(r: &mut R) -> io::Result<Option<(String, HashMap<String, String>)>> {
    let mut first = String::new();
    if r.read_line(&mut first)? == 0 {
        return Ok(None);
    }
    let mut headers = HashMap::new();
    let mut total = first.len();
    loop {
        let mut line = String::new();
        let n = r.read_line(&mut line)?;
        total += n;
        if n == 0 || total > 64 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "header"));
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok(Some((first.trim_end().to_string(), headers)))
}

/// Layani satu koneksi (keep-alive) dan panggil `handle` untuk tiap request.
/// Ditolak di tengah kiriman (belum diizinkan, diblokir, dibatalkan): pengirim masih mengirim data.
/// Langsung menutup membuat RST dan jawaban kita hilang, jadi buang datanya sebentar (maks 3 detik)
/// sampai pengirim membaca jawabannya dan menutup sendiri.
fn linger(s: &mut TcpStream) {
    let _ = s.shutdown(std::net::Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    let end = std::time::Instant::now() + Duration::from_secs(3);
    let mut buf = vec![0u8; 256 * 1024];
    while std::time::Instant::now() < end && matches!(s.read(&mut buf), Ok(n) if n > 0) {}
}

pub fn serve_conn(mut stream: TcpStream, handle: fn(&mut Request)) {
    let client = stream.peer_addr().map(|a| a.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let secure = crate::secure::is_secure(&stream);
    let (r, mut writer): (Box<dyn Read + Send>, Box<dyn Write + Send>) = if secure {
        match crate::secure::server(&mut stream) {
            Ok((r, w)) => (Box::new(r), Box::new(w)),
            Err(e) => {
                crate::log!("encrypted handshake from {client} failed: {e}");
                return;
            }
        }
    } else {
        match (stream.try_clone(), stream.try_clone()) {
            (Ok(r), Ok(w)) => (Box::new(r), Box::new(w)),
            _ => return,
        }
    };
    let mut reader = BufReader::with_capacity(256 * 1024, r);
    loop {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
        let (first, headers) = match read_head(&mut reader) {
            Ok(Some(x)) => x,
            _ => return,
        };
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("/").to_string();
        let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
        let query = form_urlencoded::parse(qs.as_bytes()).into_owned().collect();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
        let mut req = Request {
            method,
            path: path.to_string(),
            query,
            body_left: headers.get("content-length").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
            close: headers.get("connection").map(|c| c.eq_ignore_ascii_case("close")).unwrap_or(false),
            headers,
            client,
            reader,
            writer,
            secure,
            responded: false,
        };
        handle(&mut req);
        if !req.responded {
            req.fail(500, "no response");
        }
        let _ = req.writer.flush();
        if req.body_left > 0 {
            linger(&mut stream);
        }
        if req.close || req.body_left > 0 {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            return;
        }
        reader = req.reader;
        writer = req.writer;
    }
}

// ---------------------------------------------------------------- client
pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body[..self.body.len().min(200)]).into_owned()
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Object(Default::default()))
    }
}

/// Koneksi klien: polos atau terenkripsi (laptop lain yang mendukung enkripsi).
pub struct Conn {
    sock: TcpStream,
    r: Box<dyn Read + Send>,
    w: Box<dyn Write + Send>,
}

impl Conn {
    /// Salinan socket, untuk memutus koneksi dari thread lain (tombol Batal).
    pub fn socket(&self) -> Option<TcpStream> {
        self.sock.try_clone().ok()
    }

    /// Lawan bicara sudah menjawab (atau menutup) padahal kita masih mengirim?
    pub fn answered(&self) -> bool {
        if self.sock.set_nonblocking(true).is_err() {
            return false;
        }
        let r = self.sock.peek(&mut [0u8; 1]);
        let _ = self.sock.set_nonblocking(false);
        r.is_ok()
    }

    pub fn set_read_timeout(&self, t: Duration) -> io::Result<()> {
        self.sock.set_read_timeout(Some(t))
    }
}

impl Read for Conn {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.r.read(b)
    }
}

impl Write for Conn {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.w.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

pub fn connect(ip: &str, port: u16, timeout: Duration, secure: bool) -> io::Result<Conn> {
    let addr: SocketAddr = (ip, port).to_socket_addrs()?.next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "address"))?;
    let mut s = TcpStream::connect_timeout(&addr, timeout.min(Duration::from_secs(10)))?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    let _ = s.set_nodelay(true);
    let (r, w): (Box<dyn Read + Send>, Box<dyn Write + Send>) = if secure {
        let (r, w) = crate::secure::client(&mut s)?;
        (Box::new(r), Box::new(w))
    } else {
        (Box::new(s.try_clone()?), Box::new(s.try_clone()?))
    };
    Ok(Conn { sock: s, r, w })
}

/// Baca respons HTTP (status + body sesuai Content-Length, atau sampai koneksi ditutup).
pub fn read_response(s: &mut Conn) -> io::Result<Resp> {
    let mut r = BufReader::new(s);
    let (first, headers) = read_head(&mut r)?.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "no response"))?;
    let status = first.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let mut body = vec![];
    match headers.get("content-length").and_then(|v| v.trim().parse::<u64>().ok()) {
        Some(n) => {
            r.take(n.min(16 * 1024 * 1024)).read_to_end(&mut body)?;
        }
        None => {
            let _ = r.take(16 * 1024 * 1024).read_to_end(&mut body);
        }
    }
    Ok(Resp { status, body })
}

pub fn request_head(method: &str, host: &str, path: &str, headers: &[(String, String)], len: u64) -> String {
    let mut h = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {len}\r\n");
    for (k, v) in headers {
        h += &format!("{k}: {v}\r\n");
    }
    h + "\r\n"
}

/// Request JSON sederhana; error jika status bukan 200.
pub fn http_json(ip: &str, port: u16, secure: bool, method: &str, path: &str, headers: &[(String, String)],
                 body: Option<&Value>, timeout: Duration) -> Result<Value, String> {
    let data = body.map(|b| b.to_string()).unwrap_or_default();
    let mut hs = headers.to_vec();
    if body.is_some() {
        hs.push(("Content-Type".into(), "application/json".into()));
    }
    let mut s = connect(ip, port, timeout, secure).map_err(|e| e.to_string())?;
    let head = request_head(method, &host_header(ip, port), path, &hs, data.len() as u64);
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(data.as_bytes())).map_err(|e| e.to_string())?;
    let r = read_response(&mut s).map_err(|e| e.to_string())?;
    if r.status != 200 {
        return Err(format!("HTTP {}: {}", r.status, r.text()));
    }
    Ok(r.json())
}

pub fn host_header(ip: &str, port: u16) -> String {
    if ip == "127.0.0.1" {
        format!("localhost:{port}")
    } else {
        format!("{ip}:{port}")
    }
}

pub fn quote(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub fn unquote(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

// ---------------------------------------------------------------- jaringan lokal
pub struct LocalIf {
    pub ip: Ipv4Addr,
    pub broadcast: Ipv4Addr,
}

pub fn local_ifs() -> Vec<LocalIf> {
    let mut out = vec![];
    if let Ok(list) = if_addrs::get_if_addrs() {
        for i in list {
            if let if_addrs::IfAddr::V4(v4) = i.addr {
                let o = v4.ip.octets();
                if v4.ip.is_loopback() || (o[0] == 169 && o[1] == 254) {
                    continue;
                }
                let bc = v4.broadcast.unwrap_or_else(|| Ipv4Addr::new(o[0], o[1], o[2], 255));
                out.push(LocalIf { ip: v4.ip, broadcast: bc });
            }
        }
    }
    out
}

pub fn local_ips() -> Vec<String> {
    let mut v: Vec<String> = local_ifs().iter().map(|i| i.ip.to_string()).collect();
    v.sort();
    v.dedup();
    v
}
