"""
LanDrop - chat & kirim file antar laptop Windows di jaringan yang sama.
Hanya memakai Python standard library. Di-build jadi LanDrop.exe dengan PyInstaller.
"""
import ctypes
import hashlib
import http.client
import json
import mimetypes
import os
import queue
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid
import webbrowser
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

APP = "LanDrop"
VERSION = "1.6.0"
ALL = "all"  # id percakapan "Semua perangkat"
# link yang boleh dibuka dari halaman About (di browser default)
ABOUT_LINKS = {"website": "http://sandymind.my.id/", "donate": "https://saweria.co/sandymind",
               "github": "https://github.com/sandymind/landrop"}
# cek versi terbaru lewat GitHub Releases (repo public, tanpa login)
RELEASES_API = os.environ.get("LANDROP_RELEASES_API",
                              "https://api.github.com/repos/sandymind/landrop/releases/latest")
RELEASE_PREFIX = "https://github.com/sandymind/landrop/"
_update = {"t": 0.0, "data": None}


def parse_ver(s):
    nums = re.findall(r"\d+", s or "")
    return tuple(int(x) for x in nums[:3]) or (0,)


def check_update(force=False):
    """Ambil info release terbaru (cache 10 menit). Melempar exception jika gagal."""
    if not force and _update["data"] and time.time() - _update["t"] < 600:
        return _update["data"]
    import urllib.request
    req = urllib.request.Request(RELEASES_API, headers={
        "User-Agent": f"LanDrop/{VERSION}", "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=8) as r:
        d = json.load(r)
    tag = d.get("tag_name") or ""
    page = d.get("html_url") or RELEASE_PREFIX + "releases/latest"
    exe = next((a.get("browser_download_url") for a in d.get("assets", [])
                if (a.get("name") or "").lower().endswith(".exe")), None)
    if not page.startswith(RELEASE_PREFIX):
        page = RELEASE_PREFIX + "releases/latest"
    if not exe or not exe.startswith(RELEASE_PREFIX):
        exe = page
    data = {"current": VERSION, "latest": tag.lstrip("vV") or "?",
            "newer": parse_ver(tag) > parse_ver(VERSION), "page": page, "download": exe}
    _update.update(t=time.time(), data=data)
    return data

# ---------------------------------------------------------------- bahasa / language
LANGS = ("en", "id")
TEXT = {
    "en": {
        "n_online": "{n} device(s) online", "none_online": "No devices online",
        "tray_open": "Open LanDrop", "tray_folder": "Open received files folder",
        "tray_autostart": "Start with Windows", "tray_about": "About LanDrop", "tray_quit": "Quit",
        "file_received": "📎 {name} ({mb:.1f} MB) received",
        "offline": "Device is offline", "no_online": "No devices online",
        "upload_cut": "upload interrupted", "conn_cut": "connection interrupted",
        "file_changed": "the file changed or was moved while sending",
        "checksum_bad": "file arrived damaged (checksum mismatch)", "resume_bad": "cannot resume this transfer",
        "rejected": "rejected by receiver: {msg}", "bad_key": "pairing key does not match",
        "file_missing": "file not found", "bad_link": "unknown link",
        "install_q": "Install LanDrop {v} on this computer?\n\n"
                     "• Shortcuts on Desktop & Start Menu\n"
                     "• Starts automatically with Windows (can be turned off)\n\n"
                     "Choose 'No' to run without installing.",
        "install_fail": "Could not copy LanDrop. Close the running LanDrop and try again.",
        "uninstall_q": "Remove LanDrop from this computer?\n\nReceived files will not be deleted.",
        "uninstalled": "LanDrop has been removed.",
        "port_busy": "Port {port} is being used by another application.\n\n{err}",
        "shortcut_desc": "Chat and send files between laptops",
        "update_fail": "Couldn't check for updates. Check your internet connection.",
    },
    "id": {
        "n_online": "{n} perangkat online", "none_online": "Belum ada perangkat online",
        "tray_open": "Buka LanDrop", "tray_folder": "Buka folder file diterima",
        "tray_autostart": "Jalankan saat Windows menyala", "tray_about": "Tentang LanDrop", "tray_quit": "Keluar",
        "file_received": "📎 {name} ({mb:.1f} MB) diterima",
        "offline": "Perangkat sedang offline", "no_online": "Tidak ada perangkat online",
        "upload_cut": "upload terputus", "conn_cut": "koneksi terputus",
        "file_changed": "file berubah atau dipindah saat dikirim",
        "checksum_bad": "file rusak saat sampai (checksum tidak cocok)", "resume_bad": "transfer ini tidak bisa dilanjutkan",
        "rejected": "ditolak penerima: {msg}", "bad_key": "kunci pasangan tidak cocok",
        "file_missing": "file tidak ditemukan", "bad_link": "link tidak dikenal",
        "install_q": "Install LanDrop {v} di komputer ini?\n\n"
                     "• Shortcut di Desktop & Start Menu\n"
                     "• Otomatis jalan saat Windows menyala (bisa dimatikan)\n\n"
                     "Pilih 'No' untuk menjalankan tanpa install.",
        "install_fail": "Gagal menyalin LanDrop. Tutup LanDrop yang sedang berjalan lalu coba lagi.",
        "uninstall_q": "Hapus LanDrop dari komputer ini?\n\nFile yang sudah diterima tidak akan dihapus.",
        "uninstalled": "LanDrop sudah dihapus.",
        "port_busy": "Port {port} sedang dipakai aplikasi lain.\n\n{err}",
        "shortcut_desc": "Chat dan kirim file antar laptop",
        "update_fail": "Tidak bisa mengecek update. Periksa koneksi internet.",
    },
}


def current_lang():
    if S:
        return S.cfg.get("lang", "en")
    try:  # sebelum aplikasi berjalan (installer): baca dari config jika ada
        with open(os.path.join(DATA_DIR, "config.json"), encoding="utf-8") as f:
            lang = json.load(f).get("lang", "en")
        return lang if lang in LANGS else "en"
    except Exception:
        return "en"


def T(key, **kw):
    s = TEXT.get(current_lang(), TEXT["en"]).get(key) or TEXT["en"][key]
    return s.format(**kw) if kw else s
HTTP_PORT = int(os.environ.get("LANDROP_PORT", "47801"))
UDP_PORT = int(os.environ.get("LANDROP_UDP", "47800"))
DATA_DIR = os.environ.get("LANDROP_DATA") or os.path.join(
    os.environ.get("APPDATA", os.path.expanduser("~")), APP)
INSTALL_DIR = os.path.join(
    os.environ.get("LOCALAPPDATA", os.path.expanduser("~")), "Programs", APP)
INSTALLED_EXE = os.path.join(INSTALL_DIR, APP + ".exe")
FROZEN = getattr(sys, "frozen", False)
CHUNK = 1024 * 1024
RETRY_WINDOW = 120  # detik: lama mencoba menyambung ulang bila koneksi putus
PEER_TIMEOUT = 12
NO_WINDOW = 0x08000000  # CREATE_NO_WINDOW
UNINSTALL_KEY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LanDrop"
RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"


def resource(name):
    base = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))
    return os.path.join(base, name)


def now_ms():
    return int(time.time() * 1000)


def msgbox(text, title=APP, flags=0x40):
    try:
        return ctypes.windll.user32.MessageBoxW(0, text, title, flags | 0x10000)
    except Exception:
        print(text)
        return 6


def safe_name(name):
    name = os.path.basename(name.replace("\\", "/")) or "file"
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", name).strip(" .")
    return name[:180] or "file"


def unique_path(folder, name):
    base, ext = os.path.splitext(name)
    path = os.path.join(folder, name)
    i = 1
    while os.path.exists(path) or os.path.exists(path + ".part"):
        path = os.path.join(folder, f"{base} ({i}){ext}")
        i += 1
    return path


def local_ips():
    ips = set()
    try:
        for info in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET):
            ips.add(info[4][0])
    except Exception:
        pass
    try:  # alamat dari rute default
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.connect(("10.255.255.255", 1))
        ips.add(s.getsockname()[0])
        s.close()
    except Exception:
        pass
    return sorted(ip for ip in ips if not ip.startswith("127.") and not ip.startswith("169.254."))


# ---------------------------------------------------------------- state
class State:
    def __init__(self):
        os.makedirs(DATA_DIR, exist_ok=True)
        self.lock = threading.RLock()
        self.cfg_path = os.path.join(DATA_DIR, "config.json")
        self.hist_path = os.path.join(DATA_DIR, "history.json")
        self.cfg = self._load(self.cfg_path, {})
        self.cfg.setdefault("id", uuid.uuid4().hex)
        self.cfg.setdefault("name", socket.gethostname())
        self.cfg.setdefault("key", "")
        self.cfg.setdefault("save_dir", os.path.join(os.path.expanduser("~"), "Downloads", APP))
        self.cfg.setdefault("open_on_receive", True)
        self.cfg.setdefault("lang", "en")
        self.cfg.setdefault("manual", [])
        self.cfg.setdefault("known", {})
        self.history = self._load(self.hist_path, [])
        for m in self.history:  # transfer yang terputus saat app ditutup
            if m.get("status") in ("sending", "receiving"):
                m["status"] = "failed"
            if m.get("dir") == "in" and m.get("status") == "failed" and m.get("path"):
                try:  # sisa transfer putus yang tidak dilanjutkan > 3 hari
                    part = m["path"] + ".part"
                    if time.time() - os.path.getmtime(part) > 3 * 86400:
                        os.remove(part)
                except OSError:
                    pass
        self.peers = {}
        self.subs = []
        self._dirty = False
        self.about_shown = False  # dialog Tentang tampil sekali tiap aplikasi dijalankan
        self.save_cfg()
        threading.Thread(target=self._saver, daemon=True).start()

    @staticmethod
    def _load(path, default):
        try:
            with open(path, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            return default

    @staticmethod
    def _dump(path, data):
        tmp = path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(data, f, ensure_ascii=False)
        os.replace(tmp, path)

    def save_cfg(self):
        with self.lock:
            self._dump(self.cfg_path, self.cfg)

    def _saver(self):
        while True:
            time.sleep(1)
            if self._dirty:
                with self.lock:
                    self._dirty = False
                    data = list(self.history[-5000:])
                try:
                    self._dump(self.hist_path, data)
                except Exception:
                    pass

    # auth: hash dari "kunci pasangan" yang sama di semua laptop
    def key_tag(self):
        return hashlib.sha256(("tag:" + self.cfg["key"]).encode()).hexdigest()[:12]

    def auth(self):
        return hashlib.sha256(("auth:" + self.cfg["key"]).encode()).hexdigest()

    def emit(self, event, data):
        for q in list(self.subs):
            q.put((event, data))
        if event in ("peers", "settings"):
            update_tray_tip()

    def me(self):
        return {"id": self.cfg["id"], "name": self.cfg["name"], "port": HTTP_PORT,
                "ips": local_ips(), "version": VERSION, "tray": bool(TRAY and TRAY.ok)}

    def public_peers(self):
        with self.lock:
            return [dict(p) for p in self.peers.values()]

    def settings(self):
        c = self.cfg
        return {"name": c["name"], "key": c["key"], "save_dir": c["save_dir"],
                "open_on_receive": c["open_on_receive"], "manual": c["manual"], "lang": c["lang"],
                "autostart": get_autostart(), "installed": is_installed_copy(),
                "frozen": FROZEN}

    def touch_peer(self, pid, name, ip, port, manual=False):
        with self.lock:
            p = self.peers.get(pid)
            changed = p is None or p["name"] != name or p["ip"] != ip or p["port"] != port
            self.peers[pid] = {"id": pid, "name": name, "ip": ip, "port": port,
                               "seen": time.time(), "manual": manual or (p or {}).get("manual", False)}
            if self.cfg["known"].get(pid) != name:
                self.cfg["known"][pid] = name
                self.save_cfg()
        if changed:
            self.emit("peers", {"peers": self.public_peers(), "known": self.cfg["known"]})
        return changed

    def expire_peers(self):
        cut = time.time() - PEER_TIMEOUT
        with self.lock:
            gone = [k for k, p in self.peers.items() if p["seen"] < cut]
            for k in gone:
                del self.peers[k]
        if gone:
            self.emit("peers", {"peers": self.public_peers(), "known": self.cfg["known"]})

    def add_msg(self, m):
        with self.lock:
            self.history.append(m)
            self._dirty = True
        self.emit("msg", m)
        return m

    def update_msg(self, m, **kw):
        with self.lock:
            m.update(kw)
            self._dirty = True
        self.emit("msg", m)

    def find_msg(self, mid):
        with self.lock:
            for m in reversed(self.history):
                if m["id"] == mid:
                    return m
        return None


S = None  # State
TRAY = None  # tray.Tray
_last_auto_open = 0


def maybe_open_window():
    global _last_auto_open
    if S.cfg.get("open_on_receive") and not window_visible() and time.time() - _last_auto_open > 15:
        _last_auto_open = time.time()
        # di thread terpisah: transfer yang sedang diterima tidak boleh menunggu jendela
        threading.Thread(target=open_window, daemon=True).start()


# ---------------------------------------------------------------- tray icon
def update_tray_tip():
    if TRAY and S:
        n = len(S.peers)
        TRAY.set_tooltip(f"LanDrop – {S.cfg['name']}\n" +
                         (T("n_online", n=n) if n else T("none_online")))


def notify_incoming(pid, text):
    """Notifikasi balon jika jendela LanDrop sedang tidak terbuka."""
    if TRAY and not window_visible():
        TRAY.balloon(S.cfg["known"].get(pid) or "LanDrop", text)


def open_save_dir():
    os.makedirs(S.cfg["save_dir"], exist_ok=True)
    reveal(S.cfg["save_dir"])


def quit_app():
    if TRAY:
        TRAY.remove()
    os._exit(0)


def tray_menu():
    auto = get_autostart()
    n = len(S.peers)
    return [
        (T("tray_open"), open_window),
        (T("tray_folder"), open_save_dir),
        None,
        (T("n_online", n=n) if n else T("none_online"), None),
        (T("tray_autostart"), lambda: (set_autostart(not auto),
                                                    S.emit("settings", {"settings": S.settings(), "me": S.me()})), auto),
        None,
        (T("tray_about"), lambda: open_window("#about")),
        (T("tray_quit"), quit_app),
    ]


def start_tray():
    global TRAY
    if os.environ.get("LANDROP_NOTRAY"):
        return
    try:
        import tray
        TRAY = tray.Tray(resource("icon.ico"), "LanDrop", tray_menu, on_balloon_click=open_window)
        if not TRAY.start():
            TRAY = None
        update_tray_tip()
    except Exception:
        TRAY = None


# ---------------------------------------------------------------- discovery
def broadcast_targets():
    t = {"255.255.255.255"}
    for ip in local_ips():
        t.add(".".join(ip.split(".")[:3] + ["255"]))
    return t


def discovery_loop():
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    sock.bind(("", UDP_PORT))
    sock.settimeout(1.0)

    def packet(reply=False):
        return json.dumps({"app": "landrop", "v": 1, "id": S.cfg["id"], "name": S.cfg["name"],
                           "port": HTTP_PORT, "kt": S.key_tag(), "reply": reply}).encode()

    last = 0
    while True:
        if time.time() - last > 3:
            last = time.time()
            for t in broadcast_targets():
                try:
                    sock.sendto(packet(), (t, UDP_PORT))
                except OSError:
                    pass
            S.expire_peers()
        try:
            data, addr = sock.recvfrom(4096)
        except (socket.timeout, ConnectionResetError, OSError):
            continue
        try:
            d = json.loads(data.decode())
        except Exception:
            continue
        if d.get("app") != "landrop" or d.get("id") == S.cfg["id"] or d.get("kt") != S.key_tag():
            continue
        is_new = S.touch_peer(d["id"], str(d.get("name", "?"))[:60], addr[0], int(d.get("port", HTTP_PORT)))
        if is_new and not d.get("reply"):
            try:
                sock.sendto(packet(reply=True), addr)
            except OSError:
                pass


def manual_loop():
    while True:
        for addr in list(S.cfg.get("manual", [])):
            host, _, port = addr.partition(":")
            try:
                info = peer_request(host, int(port or HTTP_PORT), "GET", "/peer/hello", timeout=3)
                if info.get("id") and info["id"] != S.cfg["id"]:
                    S.touch_peer(info["id"], info.get("name", host), host, int(port or HTTP_PORT), manual=True)
            except Exception:
                pass
        time.sleep(5)


def peer_request(ip, port, method, path, body=None, timeout=15):
    conn = http.client.HTTPConnection(ip, port, timeout=timeout)
    headers = {"X-LanDrop-Auth": S.auth(), "X-From": S.cfg["id"],
               "X-From-Name": urllib.parse.quote(S.cfg["name"])}
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    conn.request(method, path, body=data, headers=headers)
    r = conn.getresponse()
    raw = r.read()
    conn.close()
    if r.status != 200:
        raise IOError(f"HTTP {r.status}: {raw[:200]!r}")
    return json.loads(raw or b"{}")


def file_headers(length, name, mime, m):
    return {"Content-Length": str(length), "Content-Type": "application/octet-stream",
            "X-LanDrop-Auth": S.auth(), "X-From": S.cfg["id"],
            "X-From-Name": urllib.parse.quote(S.cfg["name"]),
            "X-Name": urllib.parse.quote(name), "X-Mime": mime,
            "X-Msg-Id": m["id"], "X-Ts": str(m["ts"])}


class Rejected(Exception):
    """Ditolak penerima (kunci salah, dll): jangan dicoba ulang."""


def hash_prefix(path, n, hasher):
    with open(path, "rb") as f:
        while n > 0:
            b = f.read(min(1024 * 1024, n))
            if not b:
                break
            hasher.update(b)
            n -= len(b)


def peer_file_offset(p, mid):
    """Berapa byte file ini yang sudah dimiliki penerima. None = penerima versi lama."""
    try:
        r = peer_request(p["ip"], p["port"], "GET", "/peer/file-offset?id=" + mid, timeout=10)
        return int(r.get("offset", 0))
    except Exception:
        return None


def post_file_once(p, path, size, name, mime, m, offset, hasher, on_progress):
    conn = http.client.HTTPConnection(p["ip"], p["port"], timeout=60)
    try:
        conn.putrequest("POST", "/peer/file")
        h = file_headers(size - offset, name, mime, m)
        h.update({"X-Total": str(size), "X-Offset": str(offset), "X-Verify": "1"})
        for k, v in h.items():
            conn.putheader(k, v)
        conn.endheaders()
        done = offset
        with open(path, "rb") as f:
            f.seek(offset)
            while done < size:
                chunk = f.read(min(CHUNK, size - done))
                if not chunk:
                    raise Rejected(T("file_changed"))
                conn.send(chunk)
                hasher.update(chunk)
                done += len(chunk)
                on_progress(done)
        r = conn.getresponse()
        body = r.read()
        if r.status != 200:
            raise Rejected(T("rejected", msg=body[:200].decode(errors="ignore")))
        try:
            return json.loads(body or b"{}")
        except ValueError:
            return {}
    finally:
        conn.close()


def post_file(p, path, size, name, mime, m, on_progress):
    """Kirim file dari disk ke satu perangkat. Jika koneksi putus, dicoba lagi dan
    dilanjutkan dari byte terakhir yang diterima; hasilnya dicek dengan SHA-256."""
    offset, attempts, deadline = 0, 0, None
    while True:
        hasher = hashlib.sha256()
        if offset:
            hash_prefix(path, offset, hasher)
        try:
            res = post_file_once(p, path, size, name, mime, m, offset, hasher, on_progress)
            break
        except Rejected:
            raise
        except Exception as e:
            attempts += 1
            deadline = deadline or time.time() + RETRY_WINDOW
            if time.time() > deadline:
                raise
            if m.get("dir") == "out":
                S.update_msg(m, retry=attempts)
            time.sleep(min(2 ** attempts, 10))
            q = S.peers.get(p["id"]) if p.get("id") else None
            if q:
                p = q  # alamat IP bisa berubah
            off = peer_file_offset(p, m["id"])
            if off is None:  # penerima tidak terjangkau / versi lama: ulang dari awal
                offset = 0
                continue
            offset = off if 0 <= off <= size else 0
    sha = res.get("sha256")
    if sha:  # penerima versi baru: cocokkan checksum sebelum file disimpan
        ok = sha == hasher.hexdigest()
        peer_request(p["ip"], p["port"], "POST", "/peer/file-done", {"id": m["id"], "ok": ok}, timeout=30)
        if not ok:
            raise IOError(T("checksum_bad"))


SEND_LOCK = threading.Lock()


def send_paths(target, paths):
    """Kirim file langsung dari disk (dipakai jendela native): tanpa lewat browser,
    jadi ukuran file tidak dibatasi dan memori tetap kecil. Satu file per giliran."""
    with SEND_LOCK:
        for path in paths:
            try:
                if not os.path.isfile(path):
                    continue
                name = safe_name(os.path.basename(path))
                size = os.path.getsize(path)
                mime = mimetypes.guess_type(name)[0] or "application/octet-stream"
            except OSError:
                continue
            if target == ALL:
                targets = S.public_peers()
            else:
                p = S.peers.get(target)
                targets = [dict(p)] if p else []
            m = {"id": uuid.uuid4().hex, "peer": target, "dir": "out", "type": "file",
                 "name": name, "size": size, "mime": mime, "ts": now_ms(), "status": "sending",
                 "path": path}
            if target == ALL:
                m["targets"] = [p["name"] for p in targets]
            S.add_msg(m)
            if not targets:
                S.update_msg(m, status="failed", error=T("no_online") if target == ALL else T("offline"))
                continue
            total = size * len(targets)
            prog = {p["id"]: 0 for p in targets}
            st = {"last": 0.0, "t0": time.time()}
            lock = threading.Lock()

            def progress(pid, done):
                with lock:
                    prog[pid] = done
                    if time.time() - st["last"] > 0.25:
                        st["last"] = time.time()
                        d = sum(prog.values())
                        S.emit("progress", {"id": m["id"], "done": d, "total": total,
                                            "speed": d / max(time.time() - st["t0"], 0.001)})

            def one(p):
                try:
                    post_file(p, path, size, name, mime, m, lambda d: progress(p["id"], d))
                    return p["name"], None
                except Exception as e:
                    return p["name"], str(e)

            with ThreadPoolExecutor(max_workers=len(targets)) as ex:
                results = list(ex.map(one, targets))
            if target == ALL:
                finish_broadcast(m, results)
            elif results[0][1] is None:
                S.update_msg(m, status="sent", retry=None)
            else:
                S.update_msg(m, status="failed", error=results[0][1], retry=None)


def finish_broadcast(m, results):
    """results: list (nama perangkat, error atau None)."""
    ok = [n for n, e in results if e is None]
    bad = [(n, e) for n, e in results if e]
    status = "sent" if not bad else ("partial" if ok else "failed")
    S.update_msg(m, status=status, delivered=len(ok), total=len(results),
                 error="; ".join(f"{n}: {e}" for n, e in bad) or None)


# ---------------------------------------------------------------- windows helpers
def find_edge():
    for base in (os.environ.get("ProgramFiles(x86)"), os.environ.get("ProgramFiles"),
                 os.environ.get("LOCALAPPDATA")):
        if base:
            p = os.path.join(base, "Microsoft", "Edge", "Application", "msedge.exe")
            if os.path.exists(p):
                return p
    return None


def open_edge(url):
    """Cadangan jika WebView2 tidak tersedia: jendela Edge mode aplikasi, atau browser default."""
    edge = find_edge()
    try:
        if edge:
            subprocess.Popen([edge, f"--app={url}", "--window-size=1040,740"], creationflags=NO_WINDOW)
            return
    except Exception:
        pass
    webbrowser.open(url)


# ---------------------------------------------------------------- jendela aplikasi (WebView2)
# Satu jendela native yang dibuat sekali. Menutup jendela hanya menyembunyikannya ke tray,
# jadi membukanya lagi instan dan LanDrop tetap menerima file di belakang.
WIN = {"window": None, "visible": False, "loaded": False}
BLANK_PAGE = ("<html><head><style>html{background:#f4f5f7}"
              "@media(prefers-color-scheme:dark){html{background:#15181d}}</style></head><body></body></html>")


def window_visible():
    if WIN["window"]:
        return WIN["visible"]
    return bool(S and S.subs)  # mode cadangan (Edge): anggap terlihat jika halaman terbuka


def open_window(fragment=""):
    url = f"http://localhost:{HTTP_PORT}/{fragment}"
    w = WIN["window"]
    if not w:
        return open_edge(url)
    try:
        if not WIN["loaded"]:  # halaman baru dimuat saat jendela pertama kali dibuka
            WIN["loaded"] = True
            w.load_url(url)
        elif fragment == "#about":
            w.evaluate_js("showAbout()")
        w.show()
        w.restore()
        bring_to_front()  # jangan pakai w.on_top: bisa mengunci thread saat jendela belum pernah tampil
        WIN["visible"] = True
    except Exception:
        open_edge(url)


def bring_to_front():
    """Bawa jendela LanDrop (milik proses ini) ke depan lewat Win32."""
    try:
        u = ctypes.WinDLL("user32")
        pid, found = os.getpid(), []
        proc = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)

        def cb(h, _):
            p = ctypes.c_ulong()
            u.GetWindowThreadProcessId(ctypes.c_void_p(h), ctypes.byref(p))
            if p.value == pid and u.IsWindowVisible(ctypes.c_void_p(h)):
                title = ctypes.create_unicode_buffer(64)
                cls = ctypes.create_unicode_buffer(64)
                u.GetWindowTextW(ctypes.c_void_p(h), title, 64)
                u.GetClassNameW(ctypes.c_void_p(h), cls, 64)
                if title.value == "LanDrop" and cls.value != "LanDropTrayWindow":
                    found.append(h)
            return True
        u.EnumWindows(proc(cb), None)
        for h in found:
            u.SetForegroundWindow(ctypes.c_void_p(h))
    except Exception:
        pass


def run_window(start_hidden):
    """Jalankan loop jendela WebView2 di main thread (blok). False jika WebView2 tidak bisa dipakai."""
    if os.environ.get("LANDROP_NOWEBVIEW"):
        return False
    try:
        import webview
        w = webview.create_window("LanDrop", html=BLANK_PAGE, width=1040, height=740,
                                  min_size=(720, 520), hidden=True)
    except Exception:
        return False

    def on_closing():
        WIN["visible"] = False
        threading.Thread(target=w.hide, daemon=True).start()
        return False  # batalkan tutup: sembunyikan ke tray saja

    def set_visible(v):
        return lambda *a: WIN.__setitem__("visible", v)

    def on_drop(e):
        """File di-drop ke jendela: kirim langsung dari path di disk (tanpa unggah lewat browser)."""
        files = (e.get("dataTransfer") or {}).get("files") or []
        paths = [f["pywebviewFullPath"] for f in files if f.get("pywebviewFullPath")]
        missing = [f.get("name") for f in files if not f.get("pywebviewFullPath")]
        try:
            peer = w.evaluate_js("nativeDrop()")
        except Exception:
            return
        if not peer:
            return
        if any(os.path.isdir(x) for x in paths):
            w.evaluate_js("toast(t('noFolders'))")
        paths = [x for x in paths if os.path.isfile(x)]
        if paths:
            threading.Thread(target=send_paths, args=(peer, paths), daemon=True).start()
        if missing:
            w.evaluate_js(f"uploadDropped({json.dumps(missing)})")

    def on_loaded(*a):
        try:
            from webview.dom import DOMEventHandler
            w.dom.document.events.drop += DOMEventHandler(on_drop, True, True)
        except Exception:
            pass

    w.events.loaded += on_loaded
    w.events.closing += on_closing
    w.events.minimized += set_visible(False)
    w.events.restored += set_visible(True)
    w.events.maximized += set_visible(True)
    WIN["window"] = w

    def ready():
        if not start_hidden:
            open_window()

    try:
        webview.start(ready, gui="edgechromium", private_mode=True)
        return True
    except Exception:
        WIN["window"] = None
        return False


def pick_files():
    """Dialog pilih file Windows (jendela native). None jika tidak tersedia."""
    w = WIN["window"]
    if not w:
        return None
    import webview
    kind = getattr(getattr(webview, "FileDialog", None), "OPEN", None) or getattr(webview, "OPEN_DIALOG", 10)
    try:
        return list(w.create_file_dialog(kind, allow_multiple=True) or [])
    except Exception:
        return None


def clipboard_files():
    """Path file yang disalin (Ctrl+C) di File Explorer."""
    CF_HDROP = 15
    u = ctypes.WinDLL("user32")
    sh = ctypes.WinDLL("shell32")
    u.GetClipboardData.restype = ctypes.c_void_p
    u.OpenClipboard.argtypes = [ctypes.c_void_p]
    sh.DragQueryFileW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_wchar_p, ctypes.c_uint]
    sh.DragQueryFileW.restype = ctypes.c_uint
    paths = []
    for _ in range(5):
        if u.OpenClipboard(None):
            break
        time.sleep(0.05)
    else:
        return paths
    try:
        h = u.GetClipboardData(CF_HDROP)
        if h:
            for i in range(sh.DragQueryFileW(h, 0xFFFFFFFF, None, 0)):
                n = sh.DragQueryFileW(h, i, None, 0)
                buf = ctypes.create_unicode_buffer(n + 1)
                sh.DragQueryFileW(h, i, buf, n + 1)
                paths.append(buf.value)
    finally:
        u.CloseClipboard()
    return paths


def request_show_window():
    """Minta LanDrop yang sudah berjalan menampilkan jendelanya."""
    try:
        c = http.client.HTTPConnection("127.0.0.1", HTTP_PORT, timeout=3)
        c.request("POST", "/api/show-window", body=b"{}",
                  headers={"Host": "localhost", "Content-Type": "application/json", "Content-Length": "2"})
        ok = c.getresponse().status == 200
        c.close()
        if ok:
            return
    except Exception:
        pass
    open_edge(f"http://localhost:{HTTP_PORT}/")


def launch_command(extra=""):
    if FROZEN:
        cmd = f'"{sys.executable}"'
    else:
        pyw = sys.executable.replace("python.exe", "pythonw.exe")
        cmd = f'"{pyw}" "{os.path.abspath(__file__)}"'
    return (cmd + " " + extra).strip()


def get_autostart():
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as k:
            winreg.QueryValueEx(k, APP)
            return True
    except Exception:
        return False


def set_autostart(on):
    import winreg
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as k:
        if on:
            winreg.SetValueEx(k, APP, 0, winreg.REG_SZ, launch_command("--background"))
        else:
            try:
                winreg.DeleteValue(k, APP)
            except FileNotFoundError:
                pass


def is_installed_copy():
    return FROZEN and os.path.normcase(os.path.abspath(sys.executable)) == os.path.normcase(INSTALLED_EXE)


def reveal(path):
    if os.path.isdir(path):
        os.startfile(path)
    else:
        subprocess.Popen(["explorer", "/select,", os.path.normpath(path)])


# ---------------------------------------------------------------- HTTP
class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "LanDrop/" + VERSION

    def log_message(self, *a):
        pass

    # --- helpers
    def send_json(self, obj, code=200):
        data = json.dumps(obj, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def fail(self, code, text):
        self.close_connection = True
        self.send_json({"error": text}, code)

    def read_json(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}") if n else {}

    def is_local_ui(self):
        if self.client_address[0] not in ("127.0.0.1", "::1"):
            return False
        host = (self.headers.get("Host") or "").split(":")[0]
        if host not in ("localhost", "127.0.0.1"):
            return False  # cegah DNS rebinding
        origin = self.headers.get("Origin")
        if origin and urllib.parse.urlparse(origin).hostname not in ("localhost", "127.0.0.1"):
            return False  # cegah website lain memanggil API lokal
        return True

    def peer_ok(self):
        return self.headers.get("X-LanDrop-Auth") == S.auth()

    def route(self):
        u = urllib.parse.urlparse(self.path)
        return u.path, dict(urllib.parse.parse_qsl(u.query))

    # --- GET
    def do_GET(self):
        path, q = self.route()
        if path.startswith("/peer/"):
            if not self.peer_ok():
                return self.fail(403, T("bad_key"))
            if path == "/peer/hello":
                return self.send_json({"id": S.cfg["id"], "name": S.cfg["name"], "version": VERSION})
            if path == "/peer/file-offset":
                return self.peer_file_offset(q)
            return self.fail(404, "not found")
        if not self.is_local_ui():
            return self.fail(403, "forbidden")
        if path in ("/", "/index.html"):
            with open(resource("ui.html"), "rb") as f:
                data = f.read()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)
        elif path == "/icon.ico":
            p = resource("icon.ico")
            if not os.path.exists(p):
                return self.fail(404, "no icon")
            self.serve_file(p, "image/x-icon")
        elif path == "/sandymind-logo.png":
            self.serve_file(resource("sandymind-logo.png"), "image/png")
        elif path == "/api/ping":
            self.send_json({"app": APP, "id": S.cfg["id"]})
        elif path == "/api/state":
            with S.lock:
                hist = list(S.history[-3000:])
                show_about, S.about_shown = not S.about_shown, True
            self.send_json({"me": S.me(), "peers": S.public_peers(), "known": S.cfg["known"],
                            "history": hist, "settings": S.settings(), "show_about": show_about,
                            "native": bool(WIN["window"])})
        elif path == "/api/update":
            try:
                self.send_json(check_update(force=q.get("force") == "1"))
            except Exception as e:
                self.send_json({"error": T("update_fail"), "detail": str(e)[:200]}, 502)
        elif path == "/api/events":
            self.sse()
        elif path.startswith("/api/file/"):
            m = S.find_msg(path.rsplit("/", 1)[-1])
            if not m or not m.get("path") or not os.path.exists(m["path"]):
                return self.fail(404, T("file_missing"))
            self.serve_file(m["path"], m.get("mime") or "application/octet-stream")
        else:
            self.fail(404, "not found")

    def serve_file(self, p, mime):
        size = os.path.getsize(p)
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(size))
        self.send_header("Cache-Control", "max-age=3600")
        self.end_headers()
        with open(p, "rb") as f:
            shutil.copyfileobj(f, self.wfile, CHUNK)

    def sse(self):
        self.close_connection = True
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        q = queue.Queue()
        S.subs.append(q)
        try:
            self.wfile.write(b"retry: 1500\n\n")
            self.wfile.flush()
            while True:
                try:
                    ev, data = q.get(timeout=15)
                    self.wfile.write(f"event: {ev}\ndata: {json.dumps(data, ensure_ascii=False)}\n\n".encode())
                except queue.Empty:
                    self.wfile.write(b": ping\n\n")
                self.wfile.flush()
        except Exception:
            pass
        finally:
            if q in S.subs:
                S.subs.remove(q)

    # --- POST
    def do_POST(self):
        path, q = self.route()
        if path.startswith("/peer/"):
            if not self.peer_ok():
                return self.fail(403, T("bad_key"))
            if path == "/peer/text":
                return self.peer_text()
            if path == "/peer/file":
                return self.peer_file()
            if path == "/peer/file-done":
                return self.peer_file_done()
            return self.fail(404, "not found")
        if not self.is_local_ui():
            return self.fail(403, "forbidden")
        try:
            if path == "/api/send-text":
                return self.api_send_text()
            if path == "/api/send-file":
                return self.api_send_file(q)
            if path == "/api/settings":
                return self.api_settings()
            if path in ("/api/pick-files", "/api/paste-files"):
                peer = self.read_json().get("peer")
                if path == "/api/pick-files":
                    paths = pick_files()
                    if paths is None:
                        return self.send_json({"ok": True, "native": False, "count": 0})
                else:
                    paths = clipboard_files()
                paths = [x for x in paths if os.path.isfile(x)]
                if paths:
                    threading.Thread(target=send_paths, args=(peer, paths), daemon=True).start()
                return self.send_json({"ok": True, "native": True, "count": len(paths)})
            if path == "/api/show-window":
                frag = self.read_json().get("fragment", "")
                threading.Thread(target=open_window, args=(frag if frag == "#about" else "",),
                                 daemon=True).start()
                return self.send_json({"ok": True})
            if path == "/api/open-url":
                link = self.read_json().get("link", "")
                upd = _update["data"] or {}
                url = ABOUT_LINKS.get(link) or {"update": upd.get("download"),
                                                "release": upd.get("page")}.get(link)
                if not url:
                    return self.fail(400, T("bad_link"))
                webbrowser.open(url)
                return self.send_json({"ok": True})
            if path == "/api/open":
                b = self.read_json()
                m = S.find_msg(b.get("id", ""))
                if b.get("what") == "savedir":
                    open_save_dir()
                elif m and m.get("path") and os.path.exists(m["path"]):
                    if b.get("what") == "folder":
                        reveal(m["path"])
                    else:
                        os.startfile(m["path"])
                else:
                    return self.fail(404, T("file_missing"))
                return self.send_json({"ok": True})
            if path == "/api/clear":
                pid = self.read_json().get("peer")
                with S.lock:
                    S.history[:] = [m for m in S.history if m["peer"] != pid]
                    S._dirty = True
                S.emit("cleared", {"peer": pid})
                return self.send_json({"ok": True})
            if path == "/api/quit":
                self.send_json({"ok": True})
                threading.Thread(target=lambda: (time.sleep(0.3), quit_app()), daemon=True).start()
                return
            self.fail(404, "not found")
        except Exception as e:
            self.fail(500, str(e))

    def api_settings(self):
        b = self.read_json()
        with S.lock:
            if "name" in b and b["name"].strip():
                S.cfg["name"] = b["name"].strip()[:60]
            if "key" in b:
                S.cfg["key"] = b["key"]
                S.peers.clear()
            if "save_dir" in b and b["save_dir"].strip():
                os.makedirs(b["save_dir"].strip(), exist_ok=True)
                S.cfg["save_dir"] = b["save_dir"].strip()
            if "open_on_receive" in b:
                S.cfg["open_on_receive"] = bool(b["open_on_receive"])
            if b.get("lang") in LANGS:
                S.cfg["lang"] = b["lang"]
            if "add_manual" in b:
                a = b["add_manual"].strip()
                if a and a not in S.cfg["manual"]:
                    S.cfg["manual"].append(a)
            if "remove_manual" in b:
                S.cfg["manual"] = [a for a in S.cfg["manual"] if a != b["remove_manual"]]
            S.save_cfg()
        if "autostart" in b:
            set_autostart(bool(b["autostart"]))
        S.emit("peers", {"peers": S.public_peers(), "known": S.cfg["known"]})
        S.emit("settings", {"settings": S.settings(), "me": S.me()})
        self.send_json({"ok": True, "settings": S.settings()})

    def get_peer(self, pid):
        p = S.peers.get(pid)
        if not p:
            raise IOError(T("offline"))
        return p

    def api_send_text(self):
        b = self.read_json()
        pid, text = b.get("peer"), b.get("text", "")
        if pid == ALL:
            return self.api_broadcast_text(text)
        m = S.add_msg({"id": uuid.uuid4().hex, "peer": pid, "dir": "out", "type": "text",
                       "text": text, "ts": now_ms(), "status": "sending"})

        def work():
            try:
                p = self.get_peer(pid)
                peer_request(p["ip"], p["port"], "POST", "/peer/text",
                             {"id": m["id"], "text": text, "ts": m["ts"]})
                S.update_msg(m, status="sent")
            except Exception as e:
                S.update_msg(m, status="failed", error=str(e))
        threading.Thread(target=work, daemon=True).start()
        self.send_json({"ok": True, "id": m["id"]})

    def api_send_file(self, q):
        self.close_connection = True
        pid = q.get("peer")
        name = safe_name(q.get("name", "file"))
        mime = q.get("mime") or "application/octet-stream"
        length = int(self.headers.get("Content-Length") or 0)
        if pid == ALL:
            return self.api_broadcast_file(name, mime, length)
        m = S.add_msg({"id": uuid.uuid4().hex, "peer": pid, "dir": "out", "type": "file",
                       "name": name, "size": length, "mime": mime, "ts": now_ms(),
                       "status": "sending"})
        tee = None
        if mime.startswith("image/") and length <= 30 * 1024 * 1024:
            sent_dir = os.path.join(DATA_DIR, "sent")
            os.makedirs(sent_dir, exist_ok=True)
            tee_path = os.path.join(sent_dir, m["id"] + "_" + name)
            tee = open(tee_path, "wb")
            m["path"] = tee_path
        conn = None
        try:
            p = self.get_peer(pid)
            conn = http.client.HTTPConnection(p["ip"], p["port"], timeout=60)
            conn.putrequest("POST", "/peer/file")
            for k, v in file_headers(length, name, mime, m).items():
                conn.putheader(k, v)
            conn.endheaders()
            done, last, t0 = 0, 0.0, time.time()
            while done < length:
                chunk = self.rfile.read(min(CHUNK, length - done))
                if not chunk:
                    raise IOError(T("upload_cut"))
                conn.send(chunk)
                if tee:
                    tee.write(chunk)
                done += len(chunk)
                if time.time() - last > 0.25:
                    last = time.time()
                    S.emit("progress", {"id": m["id"], "done": done, "total": length,
                                        "speed": done / max(time.time() - t0, 0.001)})
            r = conn.getresponse()
            body = r.read()
            if r.status != 200:
                raise IOError(T("rejected", msg=body[:200].decode(errors="ignore")))
            if tee:
                tee.close()
                tee = None
            S.update_msg(m, status="sent")
            self.send_json({"ok": True, "id": m["id"]})
        except Exception as e:
            S.update_msg(m, status="failed", error=str(e))
            self.send_json({"ok": False, "error": str(e)}, 502)
        finally:
            if tee:
                tee.close()
            if conn:
                conn.close()

    # --- kirim ke semua perangkat online sekaligus
    def api_broadcast_text(self, text):
        targets = S.public_peers()
        if not targets:
            return self.fail(409, T("no_online"))
        m = S.add_msg({"id": uuid.uuid4().hex, "peer": ALL, "dir": "out", "type": "text",
                       "text": text, "ts": now_ms(), "status": "sending",
                       "targets": [p["name"] for p in targets]})

        def one(p):
            try:
                peer_request(p["ip"], p["port"], "POST", "/peer/text",
                             {"id": m["id"], "text": text, "ts": m["ts"]})
                return p["name"], None
            except Exception as e:
                return p["name"], str(e)

        def work():
            with ThreadPoolExecutor(max_workers=len(targets)) as ex:
                finish_broadcast(m, list(ex.map(one, targets)))
        threading.Thread(target=work, daemon=True).start()
        self.send_json({"ok": True, "id": m["id"]})

    def api_broadcast_file(self, name, mime, length):
        targets = S.public_peers()
        if not targets:
            return self.fail(409, T("no_online"))
        mid = uuid.uuid4().hex
        sent_dir = os.path.join(DATA_DIR, "sent")
        os.makedirs(sent_dir, exist_ok=True)
        path = os.path.join(sent_dir, mid + "_" + name)
        m = S.add_msg({"id": mid, "peer": ALL, "dir": "out", "type": "file", "name": name,
                       "size": length, "mime": mime, "ts": now_ms(), "status": "sending",
                       "targets": [p["name"] for p in targets]})
        # 1) simpan dulu upload dari jendela (lokal, cepat) agar bisa dikirim paralel
        try:
            with open(path, "wb") as f:
                done = 0
                while done < length:
                    chunk = self.rfile.read(min(CHUNK, length - done))
                    if not chunk:
                        raise IOError(T("upload_cut"))
                    f.write(chunk)
                    done += len(chunk)
        except Exception as e:
            try:
                os.remove(path)
            except OSError:
                pass
            S.update_msg(m, status="failed", error=str(e))
            return self.send_json({"ok": False, "error": str(e)}, 502)
        # 2) kirim ke semua perangkat bersamaan, progress digabung
        total = length * len(targets)
        prog = {p["id"]: 0 for p in targets}
        state = {"last": 0.0, "t0": time.time()}
        lock = threading.Lock()

        def on_progress(pid, done):
            with lock:
                prog[pid] = done
                if time.time() - state["last"] > 0.25:
                    state["last"] = time.time()
                    d = sum(prog.values())
                    S.emit("progress", {"id": mid, "done": d, "total": total,
                                        "speed": d / max(time.time() - state["t0"], 0.001)})

        def one(p):
            try:
                post_file(p, path, length, name, mime, m, lambda d: on_progress(p["id"], d))
                return p["name"], None
            except Exception as e:
                return p["name"], str(e)

        with ThreadPoolExecutor(max_workers=len(targets)) as ex:
            results = list(ex.map(one, targets))
        if mime.startswith("image/") and length <= 30 * 1024 * 1024:
            m["path"] = path  # simpan agar gambar tampil di chat
        else:
            try:
                os.remove(path)
            except OSError:
                pass
        finish_broadcast(m, results)
        self.send_json({"ok": True, "id": mid})

    def sender(self):
        pid = self.headers.get("X-From", "")
        name = urllib.parse.unquote(self.headers.get("X-From-Name", "")) or "?"
        p = S.peers.get(pid)
        if p:
            S.touch_peer(pid, name, self.client_address[0], p["port"], p.get("manual", False))
        else:
            S.touch_peer(pid, name, self.client_address[0], HTTP_PORT)
        return pid

    def peer_text(self):
        b = self.read_json()
        pid = self.sender()
        S.add_msg({"id": b.get("id") or uuid.uuid4().hex, "peer": pid, "dir": "in", "type": "text",
                   "text": b.get("text", ""), "ts": now_ms(), "status": "received"})
        self.send_json({"ok": True})
        notify_incoming(pid, b.get("text", ""))
        maybe_open_window()

    def peer_file(self):
        """Terima file. Pengirim versi baru mengirim X-Offset (lanjutkan transfer yang putus)
        dan X-Verify (file baru disimpan setelah checksum dicocokkan lewat /peer/file-done)."""
        self.close_connection = True
        pid = self.sender()
        name = safe_name(urllib.parse.unquote(self.headers.get("X-Name", "file")))
        mime = self.headers.get("X-Mime", "application/octet-stream")
        length = int(self.headers.get("Content-Length") or 0)
        offset = int(self.headers.get("X-Offset") or 0)
        total = int(self.headers.get("X-Total") or (offset + length))
        verify = self.headers.get("X-Verify") == "1"
        mid = self.headers.get("X-Msg-Id") or uuid.uuid4().hex
        old = S.find_msg(mid) if verify else None
        if old and (old.get("dir") != "in" or old.get("peer") != pid or not old.get("path")
                    or old.get("status") == "received"):
            old = None
        if offset:
            part = old["path"] + ".part" if old else None
            if not part or not os.path.exists(part) or os.path.getsize(part) != offset:
                return self.fail(409, T("resume_bad"))
            m, path = old, old["path"]
            S.update_msg(m, status="receiving", error=None)
        elif old:  # pengirim mengulang dari awal
            m, path = old, old["path"]
            S.update_msg(m, status="receiving", error=None, size=total)
        else:
            folder = S.cfg["save_dir"]
            os.makedirs(folder, exist_ok=True)
            path = unique_path(folder, name)
            m = S.add_msg({"id": mid, "peer": pid, "dir": "in", "type": "file",
                           "name": os.path.basename(path), "size": total, "mime": mime,
                           "ts": now_ms(), "status": "receiving", "path": path})
            maybe_open_window()
        part = path + ".part"
        hasher = hashlib.sha256() if verify else None
        try:
            if hasher and offset:
                hash_prefix(part, offset, hasher)
            done, last, t0 = offset, 0.0, time.time()
            with open(part, "ab" if offset else "wb") as f:
                while done < total:
                    chunk = self.rfile.read(min(CHUNK, total - done))
                    if not chunk:
                        raise IOError(T("conn_cut"))
                    f.write(chunk)
                    if hasher:
                        hasher.update(chunk)
                    done += len(chunk)
                    if time.time() - last > 0.25:
                        last = time.time()
                        S.emit("progress", {"id": m["id"], "done": done, "total": total,
                                            "speed": (done - offset) / max(time.time() - t0, 0.001)})
            if hasher:  # tunggu konfirmasi checksum dari pengirim
                return self.send_json({"ok": True, "sha256": hasher.hexdigest()})
            self.finish_received(m, pid, part, path)
            self.send_json({"ok": True})
        except Exception as e:
            if not verify:  # pengirim lama tidak bisa melanjutkan: buang sisa file
                try:
                    os.remove(part)
                except OSError:
                    pass
            S.update_msg(m, status="failed", error=str(e))
            try:
                self.fail(500, str(e))
            except Exception:
                pass

    def finish_received(self, m, pid, part, path):
        os.replace(part, path)
        S.update_msg(m, status="received", error=None)
        notify_incoming(pid, T("file_received", name=m["name"], mb=(m.get("size") or 0) / 1048576))

    def peer_file_done(self):
        b = self.read_json()
        pid = self.sender()
        m = S.find_msg(b.get("id", ""))
        if not m or m.get("dir") != "in" or m.get("peer") != pid or not m.get("path"):
            return self.fail(404, "not found")
        part = m["path"] + ".part"
        if not os.path.exists(part):
            return self.fail(404, "not found")
        if b.get("ok"):
            self.finish_received(m, pid, part, m["path"])
        else:
            try:
                os.remove(part)
            except OSError:
                pass
            S.update_msg(m, status="failed", error=T("checksum_bad"))
        self.send_json({"ok": True})

    def peer_file_offset(self, q):
        pid = self.headers.get("X-From", "")
        m = S.find_msg(q.get("id", ""))
        off = 0
        if m and m.get("dir") == "in" and m.get("peer") == pid and m.get("path") \
                and m.get("status") != "received":
            try:
                off = os.path.getsize(m["path"] + ".part")
            except OSError:
                off = 0
        self.send_json({"offset": off})


# ---------------------------------------------------------------- install / uninstall
def instance_running():
    try:
        c = http.client.HTTPConnection("127.0.0.1", HTTP_PORT, timeout=1.5)
        c.request("GET", "/api/ping", headers={"Host": "localhost"})
        ok = c.getresponse().status == 200
        c.close()
        return ok
    except Exception:
        return False


def quit_running_instance():
    try:
        c = http.client.HTTPConnection("127.0.0.1", HTTP_PORT, timeout=2)
        c.request("POST", "/api/quit", body=b"{}", headers={"Host": "localhost", "Content-Length": "2"})
        c.getresponse().read()
    except Exception:
        return
    for _ in range(20):
        if not instance_running():
            break
        time.sleep(0.25)
    time.sleep(0.8)  # beri waktu exe melepas file lock


def run_ps(script):
    subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script],
                   creationflags=NO_WINDOW, capture_output=True)


def ps_quote(s):
    return "'" + s.replace("'", "''") + "'"


def install():
    quit_running_instance()
    os.makedirs(INSTALL_DIR, exist_ok=True)
    for i in range(10):
        try:
            shutil.copy2(sys.executable, INSTALLED_EXE)
            break
        except PermissionError:
            time.sleep(0.5)
    else:
        msgbox(T("install_fail"), flags=0x10)
        return False
    exe = ps_quote(INSTALLED_EXE)
    wd = ps_quote(INSTALL_DIR)
    run_ps(
        "$w=New-Object -ComObject WScript.Shell;"
        "foreach($d in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){"
        f"$s=$w.CreateShortcut((Join-Path $d 'LanDrop.lnk'));$s.TargetPath={exe};"
        f"$s.WorkingDirectory={wd};$s.IconLocation={exe}+',0';$s.Description='{T("shortcut_desc")}';$s.Save()}}"
    )
    import winreg
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY) as k:
        vals = {"DisplayName": APP, "DisplayVersion": VERSION, "Publisher": APP,
                "DisplayIcon": INSTALLED_EXE, "InstallLocation": INSTALL_DIR,
                "UninstallString": f'"{INSTALLED_EXE}" --uninstall'}
        for n, v in vals.items():
            winreg.SetValueEx(k, n, 0, winreg.REG_SZ, v)
        winreg.SetValueEx(k, "NoModify", 0, winreg.REG_DWORD, 1)
        winreg.SetValueEx(k, "NoRepair", 0, winreg.REG_DWORD, 1)
        winreg.SetValueEx(k, "EstimatedSize", 0, winreg.REG_DWORD, os.path.getsize(INSTALLED_EXE) // 1024)
    # autostart default aktif agar selalu siap menerima file
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as k:
        winreg.SetValueEx(k, APP, 0, winreg.REG_SZ, f'"{INSTALLED_EXE}" --background')
    subprocess.Popen([INSTALLED_EXE, "--first-run"], creationflags=NO_WINDOW)
    return True


def uninstall():
    if msgbox(T("uninstall_q"), flags=0x04 | 0x20) != 6:
        return
    quit_running_instance()
    import winreg
    for key, val in ((UNINSTALL_KEY, None), (RUN_KEY, APP)):
        try:
            if val:
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, winreg.KEY_SET_VALUE) as k:
                    winreg.DeleteValue(k, val)
            else:
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)
        except OSError:
            pass
    run_ps("foreach($d in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){"
           "Remove-Item -LiteralPath (Join-Path $d 'LanDrop.lnk') -ErrorAction SilentlyContinue}")
    subprocess.Popen(f'cmd /c ping -n 3 127.0.0.1 >nul & rmdir /s /q "{INSTALL_DIR}"',
                     creationflags=NO_WINDOW, cwd=os.environ.get("TEMP", "C:\\"))
    msgbox(T("uninstalled"))


# ---------------------------------------------------------------- main
def main():
    global S
    args = sys.argv[1:]
    if "--uninstall" in args:
        return uninstall()
    if "--install" in args and FROZEN:  # install tanpa dialog
        install()
        return
    if FROZEN and not is_installed_copy() and "--portable" not in args:
        r = msgbox(T("install_q", v=VERSION), flags=0x03 | 0x20)
        if r == 6:
            if install():
                return
        elif r == 2:  # Cancel
            return
    background = "--background" in args
    if instance_running():
        if not background:
            request_show_window()
        return
    S = State()
    try:
        server = ThreadingHTTPServer(("0.0.0.0", HTTP_PORT), Handler)
    except OSError as e:
        msgbox(T("port_busy", port=HTTP_PORT, err=e), flags=0x10)
        return
    server.daemon_threads = True
    threading.Thread(target=discovery_loop, daemon=True).start()
    threading.Thread(target=manual_loop, daemon=True).start()
    start_tray()
    if not FROZEN:
        print(f"LanDrop berjalan di http://localhost:{HTTP_PORT}  (data: {DATA_DIR})")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    # jendela aplikasi sendiri (WebView2) di main thread; jika tidak tersedia, pakai Edge
    ran = run_window(start_hidden=background)
    WIN["window"] = None
    if not ran and not background:
        open_window()
    while True:  # tetap jalan di tray sampai "Keluar"
        time.sleep(3600)


if __name__ == "__main__":
    main()
