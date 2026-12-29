package id.sandymind.landrop

import android.media.MediaScannerConnection
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import kotlin.concurrent.thread

/**
 * Flashdisk di sebagian TV menulis sangat lambat (TCL: ~0.4 MB/s, memori TV 34 MB/s).
 * Jadi file diterima dulu ke memori TV (cepat, langsung bisa diputar), lalu dipindah ke
 * folder flashdisk di latar belakang. Pesan yang belum dipindah punya field "dest" (folder tujuan).
 */
object Mover {
    private val lock = Object()
    @Volatile private var started = false
    private const val RESERVE = 300L * 1024 * 1024

    fun stageDir(): File = File(Core.app.filesDir, "incoming").apply { mkdirs() }

    /** Folder simpan ada di flashdisk/HDD (bukan memori TV)? */
    fun isRemovable(dir: File): Boolean {
        val p = dir.absolutePath
        return p.startsWith("/storage/") && !p.startsWith("/storage/emulated/") && !p.startsWith("/storage/self/")
    }

    /** Tempat menulis file masuk: (folder tulis, folder tujuan akhir atau null jika langsung). */
    fun target(total: Long): Pair<File, File?> {
        val dest = File(Core.saveDir)
        if (!isRemovable(dest)) {
            val f = Handlers.saveFolder()
            if (f.usableSpace in 1 until total) throw IOException(Handlers.tr("Not enough space on TV storage", "Penyimpanan TV penuh") + " (${gb(f.usableSpace)})")
            return f to null
        }
        if (dest.isDirectory && dest.usableSpace in 1 until total) {
            throw IOException(Handlers.tr("Flash drive is full", "Flashdisk penuh") + " (${gb(dest.usableSpace)})")
        }
        val stage = stageDir()
        if (stage.usableSpace < total + RESERVE) {
            // memori TV tidak cukup untuk singgah: tulis langsung ke flashdisk (lambat, tapi jalan)
            return Handlers.saveFolder() to null
        }
        return stage to dest
    }

    private fun gb(b: Long) = "%.1f GB".format(b / 1e9)

    fun kick() {
        if (!started) {
            synchronized(this) {
                if (!started) {
                    started = true
                    cleanStage()
                    thread(name = "mover", isDaemon = true, priority = Thread.MIN_PRIORITY) { loop() }
                }
            }
        }
        synchronized(lock) { lock.notifyAll() }
    }

    /** Sisa file singgah yang tidak dipakai pesan mana pun (mis. aplikasi ditutup paksa). */
    private fun cleanStage() {
        val used = Core.historyFor(null, 100000).mapNotNull { it.optString("path").takeIf { p -> p.isNotEmpty() } }
            .flatMap { listOf(it, Handlers.partOf(File(it)).path) }.toSet()
        stageDir().listFiles()?.forEach { if (it.path !in used) it.delete() }
    }

    private fun loop() {
        while (true) {
            val m = Core.historyFor(null, 100000).firstOrNull { it.has("dest") && it.optString("status") == "received" }
            val moved = m != null && try { move(m) } catch (e: Exception) {
                Log.w("move ${m.optString("name")} failed: ${e.message}")
                false
            }
            if (!moved) synchronized(lock) { lock.wait(30_000) }
        }
    }

    /** Folder: ZIP di memori TV dibongkar langsung ke flashdisk. */
    private fun moveFolder(m: JSONObject, src: File, destDir: File): Boolean {
        val id = m.optString("id")
        // sisa percobaan yang terputus (flashdisk dicabut, aplikasi ditutup)
        m.optString("tmp").takeIf { it.isNotEmpty() }?.let { File(it).deleteRecursively() }
        val out = Handlers.uniquePath(destDir, m.optString("name").ifEmpty { src.name }, true)
        val tmp = Folder.tmpOf(out)
        Core.updateMsg(id) { it.put("tmp", tmp.absolutePath) }
        val total = src.length()
        Log.w("unpacking ${src.name} ($total bytes) to ${destDir.path}")
        val t0 = System.nanoTime()
        var last = 0L
        val media = try {
            Folder.unpack(src, tmp, true) { done ->
                val now = System.nanoTime()
                if (now - last <= 1_000_000_000L) true else {
                    last = now
                    Core.emit("moving", JSONObject().put("id", id).put("done", done).put("total", total))
                    Core.findMsg(id) != null
                }
            }
        } catch (e: Exception) {
            tmp.deleteRecursively()
            if (Core.findMsg(id) == null) { src.delete(); return true }
            if (e is Folder.Bad) {
                Log.w("folder ${src.name}: kept as zip: ${e.message}")
                val zip = File(src.path + ".zip")
                if (!src.renameTo(zip)) throw e
                Core.updateMsg(id) { Folder.asZip(it, zip); it.put("name", out.name + ".zip").remove("tmp") }
                return true // putaran berikutnya memindahkannya sebagai file biasa
            }
            if (destDir.canWrite()) Core.updateMsg(id) { it.put("move_error", e.message ?: "error") }
            throw e
        }
        Folder.sync()
        if (Core.findMsg(id) == null) { tmp.deleteRecursively(); src.delete(); return true }
        if (!tmp.renameTo(out)) { tmp.deleteRecursively(); throw IOException("rename failed") }
        Core.updateMsg(id) { it.put("path", out.absolutePath).put("name", out.name).remove("dest"); it.remove("move_error"); it.remove("tmp") }
        src.delete()
        Folder.scan(out, media)
        Log.w("unpacked ${out.name} in ${"%.0f".format((System.nanoTime() - t0) / 1e9)}s")
        return true
    }

    private fun move(m: JSONObject): Boolean {
        val id = m.optString("id")
        val src = File(m.optString("path"))
        val destDir = File(m.optString("dest"))
        if (!src.isFile) {
            Core.updateMsg(id) { it.remove("dest") }
            return true
        }
        destDir.mkdirs()
        if (!destDir.isDirectory || !destDir.canWrite()) return false // flashdisk dicabut: tunggu
        if (destDir.usableSpace in 1 until src.length()) {
            Core.updateMsg(id) { it.put("move_error", Handlers.tr("Flash drive is full", "Flashdisk penuh")) }
            return false
        }
        if (Folder.isFolder(m)) return moveFolder(m, src, destDir)
        val out = Handlers.uniquePath(destDir, m.optString("name").ifEmpty { src.name })
        val part = Handlers.partOf(out)
        val total = src.length()
        Log.w("moving ${src.name} (${total} bytes) to ${destDir.path}")
        val t0 = System.nanoTime()
        try {
            FileInputStream(src).use { inp ->
                FileOutputStream(part).use { f ->
                    val buf = ByteArray(CHUNK)
                    var done = 0L
                    var sinceSync = 0L
                    var last = 0L
                    while (true) {
                        val n = inp.read(buf)
                        if (n < 0) break
                        f.write(buf, 0, n)
                        done += n
                        sinceSync += n
                        // jangan menumpuk data kotor di RAM TV (2 GB): flush berkala
                        if (sinceSync >= 16L * 1024 * 1024) { f.fd.sync(); sinceSync = 0 }
                        val now = System.nanoTime()
                        if (now - last > 1_000_000_000L) {
                            last = now
                            if (Core.findMsg(id) == null) throw IOException("deleted")
                            Core.emit("moving", JSONObject().put("id", id).put("done", done).put("total", total))
                        }
                    }
                    f.fd.sync()
                }
            }
        } catch (e: Exception) {
            part.delete()
            if (e.message == "deleted") return true
            throw e
        }
        if (Core.findMsg(id) == null) { part.delete(); return true }
        if (!part.renameTo(out)) { part.delete(); throw IOException("rename failed") }
        Core.updateMsg(id) { it.put("path", out.absolutePath).put("name", out.name).remove("dest"); it.remove("move_error") }
        src.delete()
        MediaScannerConnection.scanFile(Core.app, arrayOf(out.absolutePath), null, null)
        val s = (System.nanoTime() - t0) / 1e9
        Log.w("moved ${out.name} in ${"%.0f".format(s)}s (${"%.1f".format(total / 1e6 / s.coerceAtLeast(0.001))} MB/s)")
        return true
    }
}
