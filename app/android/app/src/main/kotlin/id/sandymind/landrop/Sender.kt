package id.sandymind.landrop

import android.net.Uri
import android.provider.OpenableColumns
import com.google.crypto.tink.subtle.X25519
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.security.MessageDigest
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Mengirim ke laptop/TV LanDrop lain (sisi klien, sama dengan rust/src/transfer.rs). */
object Sender {
    private const val RETRY_WINDOW_MS = 120_000L
    private const val BUSY_WINDOW_MS = 300_000L
    /** File di bawah ini lewat jalur kecil, supaya foto tidak menunggu video besar selesai. */
    private const val SMALL = 20L * 1024 * 1024

    /**
     * Satu jalur per perangkat untuk teks, file kecil dan file besar. Perangkat berbeda berjalan bersamaan;
     * ke perangkat yang sama paling banyak satu file besar + satu file kecil sekaligus.
     */
    private val lanes = HashMap<String, ThreadPoolExecutor>()
    private fun lane(peerId: String, kind: String): ThreadPoolExecutor = synchronized(lanes) {
        lanes.getOrPut("$peerId/$kind") {
            ThreadPoolExecutor(1, 1, 30, TimeUnit.SECONDS, LinkedBlockingQueue()).apply { allowCoreThreadTimeOut(true) }
        }
    }

    fun tellCancel(peerId: String, mid: String) {
        thread(isDaemon = true) {
            try { json(peer(peerId), "POST", "/peer/file-cancel", JSONObject().put("id", mid), 5_000) } catch (_: Exception) {}
        }
    }

    class Resp(val status: Int, val body: String) {
        fun json(): JSONObject = try { JSONObject(body) } catch (_: Exception) { JSONObject() }
        fun error(): String = json().optString("error").ifEmpty { body.take(200) }
    }

    class Conn(val sock: Socket, val inp: InputStream, val out: OutputStream) : AutoCloseable {
        override fun close() = try { sock.close() } catch (_: Exception) {}
    }

    private fun connect(p: Peer, timeoutMs: Int = 60_000): Conn {
        val s = Socket()
        s.connect(InetSocketAddress(p.ip, p.port), 5000)
        s.soTimeout = timeoutMs
        s.tcpNoDelay = true
        var inp: InputStream = BufferedInputStream(s.getInputStream(), 64 * 1024)
        var out: OutputStream = s.getOutputStream()
        if (p.enc) {
            val (i, o) = client(inp, out, Core.key)
            inp = BufferedInputStream(i, 64 * 1024)
            out = o
        }
        return Conn(s, inp, out)
    }

    /** Jabat tangan sisi pengirim (lihat Secure.server). */
    private fun client(raw: InputStream, out: OutputStream, key: String): Pair<InputStream, OutputStream> {
        val priv = X25519.generatePrivateKey()
        val cpub = X25519.publicFromPrivate(priv)
        out.write(Secure.MAGIC + cpub)
        out.flush()
        val hello = ByteArray(36)
        if (!Secure.readExact(raw, hello) || !hello.copyOfRange(0, 4).contentEquals(Secure.MAGIC)) throw IOException("not LanDrop encryption")
        val spub = hello.copyOfRange(4, 36)
        return Secure.clientStreams(raw, out, key, priv, cpub, spub)
    }

    private fun headers(): MutableList<Pair<String, String>> = mutableListOf(
        "X-LanDrop-Auth" to Core.auth(), "X-From" to Core.id,
        "X-From-Name" to quote(Core.name), "X-From-Host" to quote(Core.hostLabel()),
    )

    private fun head(method: String, p: Peer, path: String, hs: List<Pair<String, String>>, len: Long): ByteArray {
        val sb = StringBuilder("$method $path HTTP/1.1\r\nHost: ${p.ip}:${p.port}\r\nConnection: close\r\nContent-Length: $len\r\n")
        for ((k, v) in hs) sb.append("$k: $v\r\n")
        return sb.append("\r\n").toString().toByteArray()
    }

    private fun readResponse(inp: InputStream): Resp {
        fun line(): String {
            val b = ByteArrayOutputStream()
            while (true) {
                val c = inp.read()
                if (c < 0) { if (b.size() == 0) throw IOException("no response"); break }
                if (c == '\n'.code) break
                b.write(c)
            }
            return b.toString("UTF-8").trimEnd('\r')
        }
        val status = line().split(' ').getOrNull(1)?.toIntOrNull() ?: 0
        var len = -1L
        while (true) {
            val l = line()
            if (l.isEmpty()) break
            val i = l.indexOf(':')
            if (i > 0 && l.substring(0, i).trim().equals("content-length", true)) len = l.substring(i + 1).trim().toLongOrNull() ?: -1
        }
        val body = ByteArrayOutputStream()
        val buf = ByteArray(8192)
        var left = if (len < 0) 16L * 1024 * 1024 else minOf(len, 16L * 1024 * 1024)
        while (left > 0) {
            val n = inp.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
            if (n < 0) break
            body.write(buf, 0, n)
            left -= n
        }
        return Resp(status, body.toString("UTF-8"))
    }

    private fun json(p: Peer, method: String, path: String, body: JSONObject?, timeoutMs: Int = 15_000): Resp {
        connect(p, timeoutMs).use { c ->
            val data = body?.toString()?.toByteArray() ?: ByteArray(0)
            val hs = headers()
            if (body != null) hs.add("Content-Type" to "application/json")
            c.out.write(head(method, p, path, hs, data.size.toLong()) + data)
            c.out.flush()
            return readResponse(c.inp)
        }
    }

    /**
     * Android membekukan aplikasi selama pemilih file terbuka; setelah itu semua perangkat sempat dianggap
     * offline sampai siarannya terdengar lagi (tiap 3 detik). Jadi tunggu sebentar. Jangan dari thread utama.
     */
    private fun peer(id: String): Peer {
        val end = System.nanoTime() + 15_000_000_000L
        while (true) {
            Core.peerList().firstOrNull { it.id == id }?.let { return it }
            if (System.nanoTime() > end) throw IOException(Handlers.tr("Device is offline", "Perangkat sedang offline"))
            Thread.sleep(200)
        }
    }

    // ------------------------------------------------------------------ teks
    fun sendText(peerId: String, text: String) {
        val mid = Core.newId()
        Core.addMsg(JSONObject().put("id", mid).put("peer", peerId).put("dir", "out").put("type", "text").put("text", text)
            .put("ts", Core.now()).put("status", "sending"))
        lane(peerId, "text").execute {
            try {
                val r = json(peer(peerId), "POST", "/peer/text", JSONObject().put("text", text).put("id", mid))
                if (r.status != 200) throw IOException(r.error())
                Core.setStatus(mid, "sent")
            } catch (e: Exception) {
                Log.w("send text to ${Core.label(peerId)} failed: ${e.message}")
                Core.setStatus(mid, "failed", e.message)
            }
        }
    }

    // ------------------------------------------------------------------ file
    data class Item(val uri: Uri, val name: String, val size: Long, val mime: String)

    fun describe(uri: Uri): Item {
        val cr = Core.app.contentResolver
        var name = uri.lastPathSegment ?: "file"
        var size = -1L
        try {
            cr.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    c.getString(0)?.let { name = it }
                    if (!c.isNull(1)) size = c.getLong(1)
                }
            }
        } catch (_: Exception) {}
        if (size < 0) size = try { cr.openFileDescriptor(uri, "r")?.use { it.statSize } ?: -1 } catch (_: Exception) { -1 }
        val mime = cr.getType(uri) ?: Handlers.mimeOf(name)
        return Item(uri, Handlers.safeName(name), size, mime)
    }

    /** Yang dikirim: satu file, atau folder sebagai aliran ZIP ([folder] = jumlah file di dalamnya). */
    private class Source(val name: String, val mime: String, val size: Long, val folder: Int?, val open: () -> InputStream)

    /**
     * Folder langsung tampil di percakapan, lalu isinya dibaca di belakang layar (ribuan file bisa beberapa
     * detik). ukuran 0 = belum selesai dibaca.
     */
    private fun sendFolder(peerId: String, uri: Uri) {
        val mid = Core.newId()
        val shown = Handlers.safeName((uri.lastPathSegment ?: "").trimEnd('/').substringAfterLast('/').substringAfterLast(':').ifEmpty { "Folder" })
        Tree.hold(uri)
        Busy.inc()
        Core.addMsg(JSONObject().put("id", mid).put("peer", peerId).put("dir", "out").put("type", "file").put("name", shown)
            .put("size", 0L).put("folder", 0).put("mime", Folder.MIME).put("ts", Core.now()).put("status", "waiting"))
        fun end() { Tree.release(); Busy.dec() }
        fun fail(e: Throwable) {
            if (Cancel.isCancelled(mid)) return
            Log.w("send folder to ${Core.label(peerId)} failed: ${e.message}")
            Core.setStatus(mid, "failed", e.message ?: e.javaClass.simpleName)
        }
        fun scan(): Pair<String, FolderZip> {
            val root = Tree.root(uri)
            val name = Handlers.safeName(root.name)
            val z = FolderZip.scan(root, name) { Cancel.isCancelled(mid) }
            Core.updateMsg(mid) { it.put("name", name).put("size", z.total).put("folder", z.files) }
            return name to z
        }
        thread(name = "scan") {
            var queued = false
            try {
                var (name, zip) = scan()
                val t0 = System.nanoTime()
                lane(peerId, if (zip.total < SMALL) "small" else "big").execute {
                    try {
                        if (Cancel.isCancelled(mid)) return@execute
                        // isinya bisa berubah selama menunggu giliran: pakai keadaan sekarang
                        if (System.nanoTime() - t0 > 3_000_000_000L) scan().let { (n, z) -> name = n; zip = z }
                        if (Cancel.isCancelled(mid)) return@execute
                        Core.setStatus(mid, "sending")
                        sendFile(peerId, Source(name, Folder.MIME, zip.total, zip.files) { zip.Stream() }, mid)
                        Core.setStatus(mid, "sent")
                    } catch (e: Throwable) { fail(e) } finally { end() }
                }
                queued = true
            } catch (e: Throwable) { fail(e) } finally { if (!queued) end() }
        }
    }

    fun sendFiles(peerId: String, uris: List<Uri>) {
        for (u in uris) {
            if (Tree.isFolder(u)) { sendFolder(peerId, u); continue }
            val it = describe(u)
            val mid = Core.newId()
            // pegang file sejak awal: izin baca dari aplikasi Galeri bisa dicabut saat layar ditutup
            var pfd = try { Core.app.contentResolver.openFileDescriptor(u, "r") } catch (e: Exception) { null }
            var why = Handlers.tr("Cannot read the file", "File tidak bisa dibaca")
            val size = if (it.size >= 0) it.size else pfd?.statSize ?: -1L
            if (pfd != null && size < 0) {
                // aliran dari cloud: tanpa ukuran, transfer tidak bisa dicek atau dilanjutkan
                try { pfd.close() } catch (_: Exception) {}
                pfd = null
                why = Handlers.tr("File size unknown. Save the file to this device first, then send it.",
                    "Ukuran file tidak diketahui. Simpan dulu filenya di perangkat ini, lalu kirim.")
            }
            Core.addMsg(JSONObject().put("id", mid).put("peer", peerId).put("dir", "out").put("type", "file").put("name", it.name)
                .put("size", size).put("mime", it.mime).put("ts", Core.now()).put("status", if (pfd == null) "failed" else "waiting")
                .apply { if (pfd == null) put("error", why) })
            if (pfd == null) continue
            Busy.inc()
            lane(peerId, if (size in 0 until SMALL) "small" else "big").execute {
                try {
                    if (Cancel.isCancelled(mid)) return@execute
                    Core.setStatus(mid, "sending")
                    sendFile(peerId, Source(it.name, it.mime, size, null) {
                        // satu pfd dipakai untuk semua percobaan: mulai dari awal, jangan ditutup di sini
                        java.nio.channels.Channels.newInputStream(FileInputStream(pfd.fileDescriptor).channel.apply { position(0) })
                    }, mid)
                    Core.setStatus(mid, "sent")
                } catch (e: Exception) {
                    if (Cancel.isCancelled(mid)) return@execute
                    Log.w("send ${it.name} to ${Core.label(peerId)} failed: ${e.message}")
                    Core.setStatus(mid, "failed", e.message)
                } finally {
                    try { pfd.close() } catch (_: Exception) {}
                    Busy.dec()
                }
            }
        }
    }

    private class Rejected(msg: String) : Exception(msg)
    private class TooMany(msg: String) : Exception(msg)

    /** Jawaban gagal dari penerima → exception yang sesuai. */
    private fun refused(r: Resp, mid: String): Exception = when (r.status) {
        409 -> IOException(r.error())
        410 -> { Cancel.stop(mid, true); Rejected(Cancel.byPeerMsg) }
        429 -> TooMany(r.error())
        else -> Rejected(r.error())
    }

    /** Jawaban bisa hilang padahal file sudah tersimpan: tanya lagi, jangan kirim ulang seluruh file. */
    private fun confirm(p: Peer, mid: String, ok: Boolean): Resp {
        var tries = 0
        while (true) {
            try {
                return json(p, "POST", "/peer/file-done", JSONObject().put("id", mid).put("ok", ok), 30_000)
            } catch (e: IOException) {
                tries++
                Log.w("send to ${p.name}: confirmation failed (#$tries): ${e.message}")
                if (tries >= 4 || Cancel.isCancelled(mid)) throw Rejected(e.message ?: "file-done")
                Cancel.sleep(mid, tries * 1000L)
            }
        }
    }

    private fun sendFile(peerId: String, f: Source, mid: String) {
        var offset = 0L
        var attempts = 0
        var deadline = 0L
        var busyUntil = 0L
        val size = f.size
        while (true) {
            if (Cancel.isCancelled(mid)) throw IOException("cancelled")
            val p = peer(peerId)
            val md = MessageDigest.getInstance("SHA-256")
            try {
                val res = postOnce(p, f, mid, offset, md)
                val sha = res.optString("sha256")
                if (sha.isNotEmpty()) {
                    val ok = sha == Core.hex(md.digest())
                    val r = confirm(p, mid, ok)
                    if (r.status != 200) throw refused(r, mid).let { x -> x as? Rejected ?: Rejected(r.error()) }
                    if (!ok) throw Rejected(Handlers.tr("Checksum mismatch", "Checksum tidak cocok"))
                }
                if (attempts > 0) Log.w("send to ${p.name} finished after $attempts retries")
                return
            } catch (e: Rejected) {
                throw IOException(e.message)
            } catch (e: Unreadable) {
                throw e
            } catch (e: TooMany) {
                // batas anti-banjir penerima: tunggu giliran, jangan gagal
                if (busyUntil == 0L) busyUntil = System.currentTimeMillis() + BUSY_WINDOW_MS
                if (System.currentTimeMillis() > busyUntil) throw IOException(e.message)
                Core.setStatus(mid, "waiting")
                Cancel.sleep(mid, 5_000)
                Core.setStatus(mid, "sending")
            } catch (e: Exception) {
                if (Cancel.isCancelled(mid)) throw e
                attempts++
                Log.w("send to ${p.name} interrupted (from byte $offset/$size), retry #$attempts: ${e.message}")
                if (deadline == 0L) deadline = System.currentTimeMillis() + RETRY_WINDOW_MS
                if (System.currentTimeMillis() > deadline) throw IOException(e.message)
                Core.updateMsg(mid) { it.put("retry", attempts) }
                Cancel.sleep(mid, minOf(1000L shl minOf(attempts, 4), 10_000L))
                if (Cancel.isCancelled(mid)) throw e
                offset = try {
                    val r = json(peer(peerId), "GET", "/peer/file-offset?id=$mid", null, 10_000)
                    if (r.json().optBoolean("cancelled")) Cancel.stop(mid, true)
                    r.json().optLong("offset", 0).takeIf { it in 0..size } ?: 0
                } catch (_: Exception) { 0 }
            }
        }
    }

    private fun postOnce(p: Peer, f: Source, mid: String, offset: Long, md: MessageDigest): JSONObject {
        val stream = f.open()
        // aliran file biasa tidak ditutup: itu akan menutup pfd yang masih dipakai percobaan berikutnya
        try { return post(p, f, stream, mid, offset, md) } finally { if (f.folder != null) stream.close() }
    }

    private fun post(p: Peer, f: Source, stream: InputStream, mid: String, offset: Long, md: MessageDigest): JSONObject {
        val size = f.size
        val buf = ByteArray(CHUNK)
        // SHA-256 dari awal file sampai titik lanjut
        var pre = 0L
        while (pre < offset) {
            if (Cancel.isCancelled(mid)) throw IOException("cancelled")
            val n = stream.read(buf, 0, minOf(offset - pre, CHUNK.toLong()).toInt())
            if (n <= 0) throw Rejected(Handlers.tr("File changed", "File berubah"))
            md.update(buf, 0, n)
            pre += n
        }
        connect(p).use { c -> return Cancel.guard(mid, c.sock) {
            val hs = headers()
            hs += listOf(
                "Content-Type" to "application/octet-stream", "X-Name" to quote(if (f.folder != null) "${f.name}.zip" else f.name), "X-Mime" to f.mime,
                "X-Msg-Id" to mid, "X-Ts" to Core.now().toString(), "X-Total" to size.toString(),
                "X-Offset" to offset.toString(), "X-Verify" to "1",
            )
            // penerima lama mengabaikan ini dan menyimpan "Nama.zip"
            if (f.folder != null) hs += listOf("X-Folder" to quote(f.name), "X-Folder-Files" to f.folder.toString())
            c.out.write(head("POST", p, "/peer/file", hs, size - offset))
            var done = offset
            val t0 = System.nanoTime()
            var last = 0L
            try {
                while (done < size) {
                    val n = stream.read(buf, 0, minOf(size - done, CHUNK.toLong()).toInt())
                    if (n <= 0) throw Rejected(Handlers.tr("File changed", "File berubah"))
                    if (Cancel.isCancelled(mid)) throw IOException("cancelled")
                    if (c.sock.getInputStream().available() > 0) throw IOException("answered") // ditolak: jangan teruskan sisanya
                    c.out.write(buf, 0, n)
                    md.update(buf, 0, n)
                    done += n
                    val now = System.nanoTime()
                    if (now - last > 250_000_000L) {
                        last = now
                        val speed = (done - offset) / ((now - t0) / 1e9).coerceAtLeast(0.001)
                        Core.emit("progress", JSONObject().put("id", mid).put("done", done).put("total", size).put("speed", speed))
                    }
                }
                c.out.flush()
            } catch (e: Rejected) {
                throw e
            } catch (e: Unreadable) {
                throw e
            } catch (e: Exception) {
                // penerima mungkin menolak lalu menutup koneksi: coba baca alasannya
                try {
                    c.sock.soTimeout = 2000
                    val r = readResponse(c.inp)
                    if (r.status >= 400 && r.status != 409) throw refused(r, mid)
                } catch (r: Rejected) { throw r } catch (r: TooMany) { throw r } catch (_: Exception) {}
                throw e
            }
            val r = readResponse(c.inp)
            if (r.status != 200) throw refused(r, mid)
            r.json()
        } }
    }
}

/** Jumlah kiriman yang sedang berjalan: layanan latar depan tetap hidup selama ada kiriman (HP). */
object Busy {
    @Volatile var n = 0
        private set
    @Synchronized fun inc() { n++; LanDropService.start(Core.app) }
    @Synchronized fun dec() { n--; if (n <= 0) { n = 0; LanDropService.maybeStop() } }
}
