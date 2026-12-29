package id.sandymind.landrop

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * HP lewat browser (sama dengan rust/src/phone.rs): TV menampilkan QR berisi link ber-token,
 * HP membuka /m lalu bisa kirim video/foto/teks ke TV tanpa install aplikasi.
 */
object Phone {
    private const val PREFIX = "ph_"
    private const val COOKIE_AGE = 400L * 86400
    private val online = HashMap<String, Int>()
    private val subs = ArrayList<Pair<String, LinkedBlockingQueue<String>>>()

    fun isPhone(id: String) = id.startsWith(PREFIX)
    fun online(): List<String> = synchronized(online) { online.keys.toList() }

    private fun html(): ByteArray = Core.app.assets.open("m.html").use { it.readBytes() }
    private fun icon(): ByteArray = Core.app.assets.open("icon.ico").use { it.readBytes() }

    private fun cookie(req: Req, name: String): String =
        req.header("Cookie").split(';').map { it.trim() }.firstOrNull { it.startsWith("$name=") }?.substringAfter('=') ?: ""

    private fun validPid(p: String) = isPhone(p) && p.length <= 40 && p.all { it.isLetterOrDigit() || it == '_' }

    private fun authed(req: Req): String? {
        val tok = Core.phoneToken
        if (tok.isEmpty() || cookie(req, "ldt") != tok) return null
        return cookie(req, "ldp").takeIf { validPid(it) }
    }

    private fun publicMsg(m: JSONObject) = JSONObject(m.toString()).apply { remove("path"); remove("targets"); remove("dest"); remove("move_error"); remove("tmp") }

    fun kickAll() = synchronized(subs) { subs.forEach { it.second.offer(": kick\n\n") } }
    fun kick(pid: String) = synchronized(subs) { subs.filter { it.first == pid }.forEach { it.second.offer(": kick\n\n") } }

    fun onEvent(event: String, data: JSONObject) {
        if (event != "msg" && event != "progress" && event != "cleared") return
        synchronized(subs) {
            if (subs.isEmpty()) return
            val peer = if (event == "progress") Core.findMsg(data.optString("id"))?.optString("peer") else data.optString("peer")
            if (peer == null || !isPhone(peer)) return
            val d = if (event == "msg") publicMsg(data) else data
            val line = "event: $event\ndata: $d\n\n"
            subs.filter { it.first == peer }.forEach { it.second.offer(line) }
        }
    }

    fun handle(req: Req) {
        val path = req.path
        if (path == "/m" || path == "/m/") {
            req.query["t"]?.let { return link(req, it) }
            return req.sendBytes(200, "text/html; charset=utf-8", html(), "Cache-Control: no-store\r\n")
        }
        if (path == "/m/icon.ico") return req.sendBytes(200, "image/x-icon", icon(), "Cache-Control: max-age=3600\r\n")
        val pid = authed(req) ?: return req.sendJson(JSONObject().put("error", "relink"), 401)
        if (Guard.isBlocked(pid) && path != "/m/api/state") return req.fail(403, Guard.blockedMsg)
        when {
            req.method == "GET" && path == "/m/api/state" -> {
                val hist = JSONArray()
                Core.historyFor(pid, 500).forEach { hist.put(publicMsg(it)) }
                req.sendJson(JSONObject()
                    .put("me", JSONObject().put("name", Core.name).put("host", Core.hostLabel()).put("kind", Core.kind))
                    .put("phone", JSONObject().put("id", pid).put("name", Core.label(pid)))
                    .put("lang", if (Handlers.tr("en", "id") == "id") "id" else "en")
                    .put("history", hist))
            }
            req.method == "POST" && path == "/m/api/hello" -> {
                val name = req.json().optString("name").trim().take(60)
                if (name.isNotEmpty() && Core.known[pid] != name) {
                    synchronized(Core) { Core.known[pid] = name }
                    Core.saveCfg()
                    Core.emit("peers", JSONObject())
                }
                req.sendJson(JSONObject().put("ok", true))
            }
            req.method == "GET" && path == "/m/api/events" -> events(req, pid)
            req.method == "POST" && path == "/m/api/text" -> {
                val text = req.json().optString("text")
                if (text.isBlank()) return req.fail(400, "empty")
                Guard.admit(pid)?.let { (code, msg) -> return req.fail(code, msg) }
                Guard.ask(pid, Handlers.tr("a message", "sebuah pesan"), 60_000)?.let { (code, msg) -> return req.fail(code, msg) }
                Core.addMsg(JSONObject().put("id", Core.newId()).put("peer", pid).put("dir", "in").put("type", "text")
                    .put("text", text).put("ts", Core.now()).put("status", "received"))
                req.sendJson(JSONObject().put("ok", true))
                Core.emit("text", JSONObject().put("from", Core.label(pid)).put("peer", pid).put("text", text))
            }
            req.method == "POST" && path == "/m/api/cancel" -> {
                val id = req.json().optString("id")
                val mine = Core.findMsg(id)?.let { it.optString("peer") == pid && it.optString("dir") == "in" } == true
                req.sendJson(JSONObject().put("ok", mine && Cancel.stop(id, true) != null))
            }
            req.method == "POST" && path == "/m/api/upload" -> upload(req, pid)
            req.method == "GET" && path.startsWith("/m/api/file/") -> file(req, pid, path.substringAfterLast('/'))
            else -> req.fail(404, "not found")
        }
    }

    private fun link(req: Req, t: String) {
        if (Core.phoneToken.isEmpty() || t != Core.phoneToken) return expired(req)
        val old = cookie(req, "ldp")
        val pid = if (validPid(old)) old else PREFIX + Core.newId().take(16)
        val attrs = "Path=/m; Max-Age=$COOKIE_AGE; HttpOnly; SameSite=Lax"
        req.sendBytes(200, "text/html; charset=utf-8", html(),
            "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nSet-Cookie: ldt=$t; $attrs\r\nSet-Cookie: ldp=$pid; $attrs\r\n")
    }

    private fun expired(req: Req) {
        val title = Handlers.tr("Link expired", "Link tidak berlaku")
        val body = Handlers.tr("Open LanDrop on the TV, then scan the QR code again.", "Buka LanDrop di TV, lalu pindai QR code-nya lagi.")
        val h = """<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>LanDrop</title><style>body{font-family:system-ui,sans-serif;background:#15181d;color:#e8eaed;display:grid;place-items:center;min-height:90vh;margin:0;text-align:center;padding:20px}
h2{margin:0 0 10px}p{color:#9aa1ab;max-width:320px;line-height:1.5}.l{font-size:48px}</style></head>
<body><div><div class="l">⇄</div><h2>$title</h2><p>$body</p></div></body></html>"""
        req.sendBytes(403, "text/html; charset=utf-8", h.toByteArray(), "Cache-Control: no-store\r\n")
    }

    private fun events(req: Req, pid: String) {
        val q = LinkedBlockingQueue<String>()
        val entry = pid to q
        synchronized(subs) { subs.add(entry) }
        val first = synchronized(online) { val n = (online[pid] ?: 0) + 1; online[pid] = n; n == 1 }
        if (first) {
            Log.w("phone connected: ${Core.label(pid)} (${req.client.hostAddress})")
            Core.emit("peers", JSONObject())
        }
        val tok = Core.phoneToken
        try {
            req.head(200, "text/event-stream", null, "Cache-Control: no-store\r\n")
            req.out.write("retry: 2000\n\n".toByteArray())
            req.out.flush()
            while (true) {
                val data = q.poll(15, TimeUnit.SECONDS) ?: ": ping\n\n"
                if (Guard.isBlocked(pid)) return
                if (Core.phoneToken != tok) {
                    req.out.write("event: relink\ndata: {}\n\n".toByteArray())
                    req.out.flush()
                    return
                }
                req.out.write(data.toByteArray())
                req.out.flush()
            }
        } catch (_: Exception) {
        } finally {
            synchronized(subs) { subs.remove(entry) }
            val gone = synchronized(online) {
                val n = (online[pid] ?: 1) - 1
                if (n <= 0) { online.remove(pid); true } else { online[pid] = n; false }
            }
            if (gone) {
                Log.w("phone disconnected: ${Core.label(pid)}")
                Core.emit("peers", JSONObject())
            }
        }
    }

    /** File dari HP: body = isi file apa adanya, langsung ditulis ke folder simpan (flashdisk). */
    private fun upload(req: Req, pid: String) {
        val name = Handlers.safeName(req.query["name"] ?: "file")
        val total = req.contentLength()
        // browser mengulang POST sendiri kalau koneksinya diputus: jangan buat transfer baru
        if (Cancel.isCancelled(req.query["id"] ?: "")) return req.fail(410, Handlers.tr("Cancelled", "Dibatalkan"))
        Guard.admit(pid)?.let { (code, msg) -> return req.fail(code, msg) }
        Guard.ask(pid, name, 60_000)?.let { (code, msg) -> return req.fail(code, msg) }
        val (folder, dest) = try { Mover.target(total) } catch (e: IOException) {
            Log.w("upload from phone ${Core.label(pid)} refused: ${e.message}")
            return req.fail(500, e.message ?: "storage")
        }
        val path = Handlers.reservePath(folder, name)
        // halaman HP memilih id sendiri supaya bisa membatalkan unggahannya
        val mid = req.query["id"]?.takeIf { it.matches(Regex("[0-9a-fA-F]{32}")) && Core.findMsg(it) == null } ?: Core.newId()
        Core.addMsg(JSONObject().put("id", mid).put("peer", pid).put("dir", "in").put("type", "file").put("name", path.name)
            .put("size", total).put("mime", Handlers.mimeOf(path.name)).put("ts", Core.now()).put("status", "receiving")
            .put("path", path.absolutePath).apply { if (dest != null) put("dest", dest.absolutePath) })
        val part = Handlers.partOf(path)
        try {
            FileOutputStream(part).use { f ->
                val buf = ByteArray(CHUNK)
                var done = 0L
                val t0 = System.nanoTime()
                var last = 0L
                while (done < total) {
                    val n = req.readBody(buf, minOf(total - done, CHUNK.toLong()).toInt())
                    if (n <= 0) throw IOException(Handlers.tr("Connection lost", "Koneksi terputus"))
                    if (Cancel.isCancelled(mid)) throw IOException("cancelled")
                    f.write(buf, 0, n)
                    done += n
                    val now = System.nanoTime()
                    if (now - last > 250_000_000L) {
                        last = now
                        val speed = done / ((now - t0) / 1e9).coerceAtLeast(0.001)
                        Core.emit("progress", JSONObject().put("id", mid).put("done", done).put("total", total).put("speed", speed))
                    }
                }
                f.fd.sync()
            }
            if (Cancel.isCancelled(mid)) throw IOException("cancelled")
            Core.finishReceived(mid, pid, part, path)
            req.sendJson(JSONObject().put("ok", true).put("id", mid))
        } catch (e: Exception) {
            if (Cancel.isCancelled(mid)) {
                part.delete()
                try { req.fail(410, Handlers.tr("Cancelled", "Dibatalkan")) } catch (_: Exception) {}
                return
            }
            Log.w("upload from phone ${Core.label(pid)} stopped: ${e.message}")
            part.delete()
            Core.setStatus(mid, "failed", e.message)
            try { req.fail(500, e.message ?: "error") } catch (_: Exception) {}
        }
    }

    /** Pratinjau gambar yang dikirim HP ini. */
    private fun file(req: Req, pid: String, id: String) {
        val m = Core.findMsg(id)?.takeIf { it.optString("peer") == pid } ?: return req.fail(404, "not found")
        val f = File(m.optString("path")).takeIf { it.isFile } ?: return req.fail(404, "not found")
        val name = m.optString("name", "file")
        val disp = if (req.query.containsKey("dl")) "attachment" else "inline"
        val ascii = name.map { if ((it.code in 32..126) && it != '"' && it != '\\') it else '_' }.joinToString("")
        req.head(200, m.optString("mime", "application/octet-stream"), f.length(),
            "Cache-Control: private, max-age=3600\r\nContent-Disposition: $disp; filename=\"$ascii\"; filename*=UTF-8''${quote(name)}\r\n")
        FileInputStream(f).use { it.copyTo(req.out, CHUNK) }
        req.out.flush()
    }
}
