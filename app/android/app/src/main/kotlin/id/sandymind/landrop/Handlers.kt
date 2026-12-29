package id.sandymind.landrop

import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.util.Locale

object Handlers {
    private val idLang get() = Locale.getDefault().language == "in" || Locale.getDefault().language == "id"
    fun tr(en: String, id: String) = if (idLang) id else en

    fun handle(req: Req) {
        if (req.path.startsWith("/peer/")) {
            if (req.header("X-LanDrop-Auth") != Core.auth()) return req.fail(403, tr("Different pairing key", "Pairing key berbeda"))
            if (Guard.isBlocked(req.header("X-From"))) return req.fail(403, Guard.blockedMsg)
            return when (req.method to req.path) {
                "GET" to "/peer/hello" -> req.sendJson(JSONObject().put("id", Core.id).put("name", Core.name)
                    .put("host", Core.hostLabel()).put("version", Core.version).put("enc", 1).put("kind", Core.kind))
                "GET" to "/peer/file-offset" -> fileOffset(req)
                "POST" to "/peer/text" -> text(req)
                "POST" to "/peer/file" -> file(req)
                "POST" to "/peer/file-done" -> fileDone(req)
                "POST" to "/peer/file-cancel" -> Cancel.fromPeer(req)
                else -> req.fail(404, "not found")
            }
        }
        if (req.path == "/m" || req.path.startsWith("/m/")) return Phone.handle(req)
        req.fail(404, "not found")
    }

    fun safeName(name: String): String {
        val base = name.replace('\\', '/').substringAfterLast('/')
        val cleaned = base.map { if ("<>:\"/\\|?*".contains(it) || it.code < 32) '_' else it }.joinToString("")
            .trim(' ', '.')
        val cut = cleaned.take(180)
        return cut.ifEmpty { "file" }
    }

    /** Nama yang belum dipakai + langsung buat .part-nya, supaya dua transfer bersamaan tidak menulis ke file yang sama. */
    @Synchronized
    fun reservePath(folder: File, name: String, dir: Boolean = false): File {
        val p = uniquePath(folder, name, dir)
        try { partOf(p).createNewFile() } catch (_: IOException) {}
        return p
    }

    fun uniquePath(folder: File, name: String, dir: Boolean = false): File {
        fun free(p: File) = !p.exists() && !partOf(p).exists() && !(dir && Folder.tmpOf(p).exists())
        var p = File(folder, name)
        if (free(p)) return p
        val dot = name.lastIndexOf('.')
        val (stem, ext) = if (dot > 0 && !dir) name.substring(0, dot) to name.substring(dot) else name to ""
        var i = 1
        while (true) {
            p = File(folder, "$stem ($i)$ext")
            if (free(p)) return p
            i++
        }
    }

    fun partOf(p: File) = File(p.path + ".part")

    fun mimeOf(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
    }

    /** Folder simpan siap ditulis? Jika tidak, alasan yang dikirim ke pengirim. */
    fun saveFolder(): File {
        val d = File(Core.saveDir)
        d.mkdirs()
        if (!d.isDirectory) throw IOException(tr("TV storage folder not found (flash drive unplugged?)", "Folder simpan di TV tidak ada (flashdisk dicabut?)"))
        if (!d.canWrite()) throw IOException(tr("TV storage folder is read-only", "Folder simpan di TV tidak bisa ditulis"))
        return d
    }

    private fun sender(req: Req): String {
        val pid = req.header("X-From")
        val name = unquote(req.header("X-From-Name")).take(60)
        val host = unquote(req.header("X-From-Host")).take(60)
        if (pid.isNotEmpty()) {
            val old = Core.peerList().firstOrNull { it.id == pid }
            Core.touchPeer(pid, name.ifEmpty { old?.name ?: "?" }, host, req.client.hostAddress ?: "", old?.port ?: Core.HTTP_PORT,
                if (req.secure) true else null)
        }
        return pid
    }

    private fun text(req: Req) {
        val b = req.json()
        val pid = sender(req)
        val text = b.optString("text")
        val id = b.optString("id").ifEmpty { Core.newId() }
        Guard.admit(pid)?.let { (code, msg) -> return req.fail(code, msg) }
        Guard.ask(pid, tr("a message", "sebuah pesan"), 12_000)?.let { (code, msg) -> return req.fail(code, msg) }
        Core.addMsg(JSONObject().put("id", id).put("peer", pid).put("dir", "in").put("type", "text").put("text", text)
            .put("ts", Core.now()).put("status", "received"))
        req.sendJson(JSONObject().put("ok", true))
        Core.emit("text", JSONObject().put("from", Core.label(pid)).put("peer", pid).put("text", text))
    }

    private fun hashPrefix(f: File, len: Long, md: MessageDigest) {
        RandomAccessFile(f, "r").use { r ->
            val buf = ByteArray(CHUNK)
            var left = len
            while (left > 0) {
                val n = r.read(buf, 0, minOf(left, CHUNK.toLong()).toInt())
                if (n <= 0) throw IOException("short")
                md.update(buf, 0, n)
                left -= n
            }
        }
    }

    /** File dari laptop (sama dengan transfer::peer_file di Rust): bisa dilanjutkan & dicek SHA-256. */
    private fun file(req: Req) {
        val pid = sender(req)
        // folder: isinya ZIP, dibongkar setelah checksum cocok (Folder.kt)
        val dirName = unquote(req.header("X-Folder"))
        val isDir = dirName.isNotEmpty() && req.header("X-Verify") == "1"
        val name = safeName(if (isDir) dirName else unquote(req.header("X-Name")))
        val mime = if (isDir) Folder.MIME else req.header("X-Mime").ifEmpty { mimeOf(name) }
        val length = req.contentLength()
        val offset = req.header("X-Offset").toLongOrNull() ?: 0L
        val total = req.header("X-Total").toLongOrNull() ?: (offset + length)
        val verify = req.header("X-Verify") == "1"
        val mid = req.header("X-Msg-Id").ifEmpty { Core.newId() }
        if (Cancel.isCancelled(mid) || Core.findMsg(mid)?.optString("status") == "cancelled") return req.fail(410, Cancel.byPeerMsg)
        val old = (if (verify) Core.findMsg(mid) else null)?.takeIf {
            it.optString("dir") == "in" && it.optString("peer") == pid && it.has("path") && it.optString("status") != "received"
        }
        val path: File
        if (offset > 0) {
            if (old == null) {
                Log.w("resume from ${Core.label(pid)} refused: unknown transfer")
                return req.fail(409, tr("Cannot resume", "Tidak bisa dilanjutkan"))
            }
            path = File(old.getString("path"))
            if (partOf(path).length() != offset) return req.fail(409, tr("Cannot resume", "Tidak bisa dilanjutkan"))
            Core.setStatus(mid, "receiving")
        } else if (old != null) {
            path = File(old.getString("path"))
            Core.updateMsg(mid) { it.put("status", "receiving").put("size", total).remove("error") }
        } else {
            Guard.admit(pid)?.let { (code, msg) -> return req.fail(code, msg) }
            Guard.ask(pid, name, 12_000)?.let { (code, msg) -> return req.fail(code, msg) }
            val (folder, dest) = try { Mover.target(total) } catch (e: IOException) {
                Log.w("receive from ${Core.label(pid)} refused: ${e.message}")
                return req.fail(500, e.message ?: "storage")
            }
            path = reservePath(folder, name, isDir)
            Core.addMsg(JSONObject().put("id", mid).put("peer", pid).put("dir", "in").put("type", "file").put("name", path.name)
                .put("size", total).put("mime", mime).put("ts", Core.now()).put("status", "receiving").put("path", path.absolutePath)
                .apply { if (dest != null) put("dest", dest.absolutePath) }
                .apply { if (isDir) put("folder", req.header("X-Folder-Files").toLongOrNull() ?: 0L) })
        }
        val part = partOf(path)
        val md = if (verify) MessageDigest.getInstance("SHA-256") else null
        try {
            if (md != null && offset > 0) hashPrefix(part, offset, md)
            FileOutputStream(part, offset > 0).use { f ->
                val buf = ByteArray(CHUNK)
                var done = offset
                val t0 = System.nanoTime()
                var last = 0L
                while (done < total) {
                    val n = req.readBody(buf, minOf(total - done, CHUNK.toLong()).toInt())
                    if (n <= 0) throw IOException(tr("Connection lost", "Koneksi terputus"))
                    if (Cancel.isCancelled(mid)) throw IOException("cancelled")
                    f.write(buf, 0, n)
                    md?.update(buf, 0, n)
                    done += n
                    val now = System.nanoTime()
                    if (now - last > 250_000_000L) {
                        last = now
                        val speed = (done - offset) / ((now - t0) / 1e9).coerceAtLeast(0.001)
                        Core.emit("progress", JSONObject().put("id", mid).put("done", done).put("total", total).put("speed", speed))
                    }
                }
                f.fd.sync()
            }
        } catch (e: Exception) {
            if (Cancel.isCancelled(mid)) {
                part.delete()
                return try { req.fail(410, Cancel.byPeerMsg) } catch (_: Exception) {}
            }
            Log.w("receive from ${Core.label(pid)} (${req.client.hostAddress}) stopped: ${e.message}${if (verify) " (sender can resume)" else ""}")
            if (!verify) part.delete()
            Core.setStatus(mid, "failed", e.message)
            if (Cancel.isCancelled(mid)) part.delete() // Batal ditekan tepat saat koneksi putus
            return try { req.fail(500, e.message ?: "error") } catch (_: Exception) {}
        }
        if (Cancel.isCancelled(mid)) {
            part.delete()
            return req.fail(410, Cancel.byPeerMsg)
        }
        if (md != null) {
            // tunggu konfirmasi checksum dari pengirim (/peer/file-done)
            return req.sendJson(JSONObject().put("ok", true).put("sha256", Core.hex(md.digest())))
        }
        try {
            Core.finishReceived(mid, pid, part, path)
            req.sendJson(JSONObject().put("ok", true))
        } catch (e: Exception) {
            req.fail(500, e.message ?: "error")
        }
    }

    private fun fileDone(req: Req) {
        val b = req.json()
        val pid = sender(req)
        val id = b.optString("id")
        val m = Core.findMsg(id)?.takeIf { it.optString("dir") == "in" && it.optString("peer") == pid && it.has("path") }
            ?: return req.fail(404, "not found")
        val path = File(m.getString("path"))
        val part = partOf(path)
        if (Cancel.isCancelled(id)) {
            part.delete()
            return req.fail(410, Cancel.byPeerMsg)
        }
        // sudah selesai, jawaban sebelumnya hilang di jalan
        if (m.optString("status") == "received") return req.sendJson(JSONObject().put("ok", true))
        if (b.optBoolean("ok") && Folder.isFolder(m)) {
            if (!part.exists() && m.optString("status") != "receiving") return req.fail(404, "not found")
            val err = Folder.done(id) { Core.finishReceived(id, pid, part, path) }
            return if (err == null) req.sendJson(JSONObject().put("ok", true)) else req.fail(500, err)
        }
        if (!part.exists()) return req.fail(404, "not found")
        if (b.optBoolean("ok")) {
            try { Core.finishReceived(id, pid, part, path) } catch (e: Exception) { return req.fail(500, e.message ?: "error") }
        } else {
            part.delete()
            Log.w("receive from ${Core.label(pid)}: checksum mismatch, file discarded")
            Core.setStatus(id, "failed", tr("Checksum mismatch", "Checksum tidak cocok"))
        }
        req.sendJson(JSONObject().put("ok", true))
    }

    private fun fileOffset(req: Req) {
        val pid = req.header("X-From")
        val id = req.query["id"] ?: ""
        val m = Core.findMsg(id)
        if (m != null && m.optString("status") == "cancelled" && m.optString("peer") == pid) {
            // offset = ukuran penuh: pengirim lama lalu mengirim badan kosong dan pasti membaca jawaban 410
            return req.sendJson(JSONObject().put("offset", m.optLong("size", 0)).put("cancelled", true))
        }
        val off = m?.takeIf {
            it.optString("dir") == "in" && it.optString("peer") == pid && it.has("path") && it.optString("status") != "received"
        }?.let { partOf(File(it.getString("path"))).takeIf { p -> p.exists() }?.length() } ?: 0L
        req.sendJson(JSONObject().put("offset", off))
    }
}
