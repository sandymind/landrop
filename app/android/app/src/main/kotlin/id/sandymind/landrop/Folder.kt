package id.sandymind.landrop

import android.media.MediaScannerConnection
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

/**
 * Terima folder (pasangan rust/src/folder.rs): folder datang sebagai satu ZIP tanpa kompresi dengan
 * header X-Folder. Setelah SHA-256 cocok, ZIP dibongkar jadi folder biasa. Kalau tidak bisa, ZIP-nya
 * disimpan supaya isinya tidak hilang.
 */
object Folder {
    const val MIME = "inode/directory"
    private const val BIG = 0xFFFFFFFFL

    /** ZIP rusak atau memuat nama yang tidak boleh: percuma dicoba lagi. */
    class Bad(msg: String) : IOException(msg)

    fun isFolder(m: JSONObject) = m.has("folder")
    fun tmpOf(p: File) = File(p.path + ".landrop-unpack")

    private class Item(val rel: String, val off: Long, val size: Long, val mtime: Long, val dir: Boolean)

    private fun at(f: RandomAccessFile, pos: Long, n: Int): ByteBuffer {
        val b = ByteArray(n)
        f.seek(pos)
        f.readFully(b)
        return ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN)
    }
    private fun ByteBuffer.u16(i: Int) = getShort(i).toInt() and 0xFFFF
    private fun ByteBuffer.u32(i: Int) = getInt(i).toLong() and BIG

    /** Aturan Windows/FAT juga berlaku di flashdisk. Ditolak, bukan "dibersihkan". */
    private fun safePart(p: String): Boolean {
        val stem = p.substringBefore('.').trimEnd().uppercase(java.util.Locale.ROOT)
        val device = stem in setOf("CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$") ||
            ((stem.startsWith("COM") || stem.startsWith("LPT")) && stem.length == 4)
        return p.isNotEmpty() && !p.endsWith('.') && !p.endsWith(' ') && !device && p.none { it in "<>:\"/\\|?*" || it.code < 32 }
    }

    /** Daftar isi, diperiksa seluruhnya sebelum satu file pun ditulis. Hanya bentuk ZIP buatan LanDrop. */
    private fun list(f: RandomAccessFile): List<Item> {
        val len = f.length()
        if (len < 22) throw Bad("zip")
        val e = at(f, len - 22, 22)
        if (e.u32(0) != 0x06054b50L) throw Bad("zip end")
        var n = e.u16(10).toLong()
        var cd = e.u32(12)
        var off = e.u32(16)
        if ((n == 0xFFFFL || cd == BIG || off == BIG) && len >= 98) {
            val z = at(f, len - 98, 56)
            if (z.u32(0) != 0x06064b50L) throw Bad("zip64")
            n = z.getLong(32); cd = z.getLong(40); off = z.getLong(48)
        }
        if (off < 0 || cd < 0 || n < 0 || off > len || cd > len - off || cd > (64L shl 20) || n > cd / 46) throw Bad("zip size")
        val b = at(f, off, cd.toInt())
        val out = ArrayList<Item>(n.toInt())
        var i = 0
        var sum = 0L
        repeat(n.toInt()) {
            if (b.u32(i) != 0x02014b50L || b.u16(i + 10) != 0) throw Bad("zip entry")
            var size = b.u32(i + 24)
            val nl = b.u16(i + 28)
            val xl = b.u16(i + 30)
            var pos = b.u32(i + 42)
            val name = String(b.array(), i + 46, nl, Charsets.UTF_8)
            if (name.contains('\uFFFD')) throw Bad("zip name")
            var j = i + 46 + nl
            val end = j + xl
            var mtime = 0L
            while (j + 4 <= end) {
                val l = b.u16(j + 2)
                when (b.u16(j)) {
                    1 -> {
                        var k = j + 4
                        if (size == BIG) { size = b.getLong(k); k += 16 }
                        if (pos == BIG) pos = b.getLong(k)
                    }
                    0x5455 -> if (l >= 5) mtime = b.u32(j + 5)
                }
                j += 4 + l
            }
            i = end + b.u16(i + 32)
            // bagian pertama = nama folder di pengirim; di sini namanya bisa jadi "Nama (1)"
            val dir = name.endsWith('/')
            val parts = name.trimEnd('/').split('/').drop(1)
            if (!parts.all { safePart(it) }) throw Bad("name not allowed: $name")
            if (size < 0 || pos < 0 || pos >= off || size > len - sum || (dir && size > 0) || (!dir && parts.isEmpty())) throw Bad("zip range")
            sum += size
            out.add(Item(parts.joinToString("/"), pos, size, mtime, dir))
        }
        return out
    }

    /**
     * Bongkar [zip] ke folder baru [dest]; mengembalikan file media untuk galeri/pemutar.
     * [flush]: flashdisk lambat, jangan menumpuk data di RAM TV. [step] = false → berhenti.
     */
    fun unpack(zip: File, dest: File, flush: Boolean, step: (Long) -> Boolean): List<String> {
        val media = ArrayList<String>()
        RandomAccessFile(zip, "r").use { f ->
            val len = f.length()
            val items = try { list(f) } catch (e: Bad) { throw e } catch (e: RuntimeException) { throw Bad("zip: ${e.message}") }
            if (!dest.mkdirs()) throw IOException("mkdir ${dest.name}")
            val buf = ByteArray(CHUNK)
            var done = 0L
            var dirty = 0L
            for (it in items) {
                val to = if (it.rel.isEmpty()) dest else File(dest, it.rel)
                if (it.dir) {
                    if (!to.isDirectory && !to.mkdirs()) throw IOException("mkdir ${it.rel}")
                    continue
                }
                to.parentFile?.let { p -> if (!p.isDirectory && !p.mkdirs()) throw IOException("mkdir ${it.rel}") }
                val h = at(f, it.off, 30)
                val data = it.off + 30 + h.u16(26) + h.u16(28)
                if (h.u32(0) != 0x04034b50L || data > len || it.size > len - data) throw Bad("zip local")
                f.seek(data)
                if (to.exists()) throw Bad("duplicate name: ${it.rel}") // "a.txt" dan "A.txt"
                FileOutputStream(to).use { o ->
                    var left = it.size
                    while (left > 0) {
                        val n = f.read(buf, 0, minOf(left, buf.size.toLong()).toInt())
                        if (n <= 0) throw Bad("zip short")
                        o.write(buf, 0, n)
                        left -= n
                        done += n
                        dirty += n
                        if (flush && dirty >= 16L * 1024 * 1024) { o.fd.sync(); dirty = 0 }
                        if (!step(done)) throw IOException("cancelled")
                    }
                }
                if (it.mtime > 0) to.setLastModified(it.mtime * 1000)
                if (media.size < 5000 && Popup.isPlayable(it.rel, "")) media.add(it.rel)
                if (!step(done)) throw IOException("cancelled")
            }
        }
        return media
    }

    /** Pastikan hasil bongkar benar-benar tersimpan sebelum ZIP-nya dihapus. */
    fun sync() { try { Runtime.getRuntime().exec(arrayOf("sync")).waitFor() } catch (_: Exception) {} }

    fun scan(dir: File, media: List<String>) {
        if (media.isNotEmpty()) MediaScannerConnection.scanFile(Core.app, media.map { File(dir, it).absolutePath }.toTypedArray(), null, null)
    }

    /** Jadikan pesan folder ini file ZIP biasa. */
    fun asZip(m: JSONObject, zip: File) {
        m.put("path", zip.absolutePath).put("name", zip.name).put("mime", "application/zip").put("note", "zip")
        m.remove("folder"); m.remove("unpacking")
    }

    private fun keepZip(part: File, path: File): File {
        val zip = Handlers.uniquePath(path.parentFile!!, path.name + ".zip")
        if (!part.renameTo(zip)) throw IOException("rename failed")
        return zip
    }

    /** ZIP sudah utuh di [part]: bongkar di folder simpan. Mengembalikan hasil akhirnya. */
    fun finish(mid: String, pid: String, part: File, path: File): File {
        val total = part.length()
        val tmp = tmpOf(path)
        tmp.deleteRecursively()
        Core.updateMsg(mid) { if (it.optString("status") != "cancelled") it.put("status", "receiving").put("unpacking", true) }
        var out: File? = null
        try {
            val t0 = System.nanoTime()
            var last = 0L
            val media = unpack(part, tmp, Mover.isRemovable(path)) { done ->
                val now = System.nanoTime()
                if (now - last > 250_000_000L) {
                    last = now
                    Core.emit("progress", JSONObject().put("id", mid).put("done", done).put("total", total)
                        .put("speed", done / ((now - t0) / 1e9).coerceAtLeast(0.001)))
                }
                !Cancel.isCancelled(mid)
            }
            sync()
            val to = if (path.exists()) Handlers.uniquePath(path.parentFile!!, path.name, true) else path
            if (!tmp.renameTo(to)) throw IOException("rename failed")
            out = to
            if (!Cancel.isCancelled(mid)) {
                part.delete()
                Core.updateMsg(mid) { it.put("path", to.absolutePath).put("name", to.name).remove("unpacking") }
                scan(to, media)
                return to
            }
        } catch (e: Exception) {
            tmp.deleteRecursively()
            if (!Cancel.isCancelled(mid)) {
                Log.w("folder from ${Core.label(pid)}: kept as zip: ${e.message}")
                val zip = keepZip(part, path)
                Core.updateMsg(mid) { asZip(it, zip) }
                return zip
            }
        }
        out?.deleteRecursively()
        part.delete()
        throw IOException("cancelled")
    }

    /**
     * Aplikasi berhenti saat membongkar: isinya sudah utuh dan pengirim mungkin sudah melihat
     * "Terkirim", jadi ZIP-nya disimpan.
     */
    fun rescue(m: JSONObject): Boolean {
        if (!isFolder(m) || m.optString("dir") != "in" || m.has("dest") || m.optString("status") == "received") return false
        val path = File(m.optString("path"))
        val tmp = tmpOf(path)
        val part = Handlers.partOf(path)
        if (!tmp.isDirectory) return false
        m.remove("unpacking")
        if (part.length() == m.optLong("size", -1) && m.optString("status") != "cancelled") {
            try {
                asZip(m, keepZip(part, path))
                m.put("status", "received").remove("error")
            } catch (_: IOException) { return false }
        }
        thread(isDaemon = true) { tmp.deleteRecursively() }
        return true
    }

    private val work = HashMap<String, String?>()

    /**
     * Membongkar bisa lama, sedangkan pengirim hanya menunggu 30 detik: kerjakan di thread sendiri dan
     * jawab setelah selesai atau setelah 20 detik (isinya toh sudah sampai utuh). null = berhasil.
     */
    fun done(id: String, f: () -> Unit): String? {
        synchronized(work) {
            if (!work.containsKey(id)) {
                work[id] = null
                Busy.inc()
                thread(name = "unpack") {
                    var err = ""
                    try { f() } catch (e: Throwable) {
                        err = e.message ?: "error"
                        Core.updateMsg(id) { it.remove("unpacking") }
                        Core.setStatus(id, "failed", err)
                    } finally { Busy.dec() }
                    synchronized(work) { work[id] = err }
                }
            }
        }
        val end = System.nanoTime() + 20_000_000_000L
        while (System.nanoTime() < end) {
            synchronized(work) { work[id] }?.let { return it.ifEmpty { null } }
            Thread.sleep(50)
        }
        return null
    }
}
