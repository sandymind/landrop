package id.sandymind.landrop

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.util.Calendar
import java.util.zip.CRC32

/** Satu file atau folder yang bisa dikirim: dari penyimpanan (TV) atau pemilih folder Android (HP). */
interface Node {
    val name: String
    val dir: Boolean
    val size: Long // < 0 = tidak diketahui
    val mtime: Long // detik
    fun children(): List<Node>
    fun open(): InputStream
}

class FileNode(private val f: File) : Node {
    override val name: String = f.name
    override val dir = f.isDirectory
    override val size = if (dir) 0 else f.length()
    override val mtime = f.lastModified() / 1000
    override fun children() = (f.listFiles() ?: throw IOException("cannot read")).map { FileNode(it) }
    override fun open(): InputStream = FileInputStream(f)
}

/** Isi folder tidak bisa dibaca atau berubah saat dikirim: percuma dicoba lagi. */
class Unreadable(msg: String) : IOException(msg)

/**
 * Kirim folder (pasangan rust/src/folder.rs): satu ZIP tanpa kompresi yang dibuat sambil dikirim.
 * Dari rencana yang sama selalu keluar byte yang sama, jadi bisa dilanjutkan setelah putus.
 */
class FolderZip private constructor(private val entries: List<Entry>) {
    private class Entry(val node: Node, val path: ByteArray, val size: Long, val mtime: Long, val dir: Boolean) {
        val shown get() = String(path, Charsets.UTF_8)
        // dihitung sekali: zona waktu HP bisa berubah di tengah kiriman
        val dos = dosTime(mtime)
    }

    val files = entries.count { !it.dir }
    val total: Long

    init {
        var off = 0L
        var cd = 0L
        for (e in entries) {
            cd += central(e, 0, off).size
            off += local(e).size + e.size + tail(e, 0).size
        }
        total = off + cd + end(off, cd).size
    }

    /** Penulis angka little-endian. */
    private class Le : ByteArrayOutputStream(96) {
        fun u16(vararg v: Int) = apply { for (x in v) { write(x); write(x ushr 8) } }
        fun u32(vararg v: Long) = apply { for (x in v) for (i in 0..3) write((x ushr (8 * i)).toInt()) }
        fun u64(vararg v: Long) = apply { for (x in v) for (i in 0..7) write((x ushr (8 * i)).toInt()) }
        fun raw(b: ByteArray) = apply { write(b, 0, b.size) }
    }

    private fun Le.stamp(e: Entry) = apply { u16(0x5455, 5); write(1); u32(e.mtime) }
    private fun flags(e: Entry) = if (e.dir) 0x0800 else 0x0808 // nama UTF-8; CRC menyusul setelah isi file

    private fun local(e: Entry): ByteArray {
        val big = e.size >= BIG
        val s = minOf(e.size, BIG)
        val v = Le().u32(0x04034b50).u16(if (big) 45 else 20, flags(e), 0, e.dos.first, e.dos.second).u32(0, s, s)
            .u16(e.path.size, if (big) 29 else 9).raw(e.path)
        if (big) v.u16(1, 16).u64(e.size, e.size)
        return v.stamp(e).toByteArray()
    }

    private fun tail(e: Entry, crc: Long): ByteArray {
        if (e.dir) return ByteArray(0)
        val v = Le().u32(0x08074b50, crc)
        return (if (e.size >= BIG) v.u64(e.size, e.size) else v.u32(e.size, e.size)).toByteArray()
    }

    private fun central(e: Entry, crc: Long, off: Long): ByteArray {
        val x = Le()
        if (e.size >= BIG) x.u64(e.size, e.size)
        if (off >= BIG) x.u64(off)
        val big = x.size() > 0
        val need = if (big) 45 else 20
        val s = minOf(e.size, BIG)
        val v = Le().u32(0x02014b50).u16(need, need, flags(e), 0, e.dos.first, e.dos.second).u32(crc, s, s)
            .u16(e.path.size, 9 + (if (big) 4 + x.size() else 0), 0, 0, 0).u32(if (e.dir) 0x10 else 0x20, minOf(off, BIG)).raw(e.path)
        if (big) v.u16(1, x.size()).raw(x.toByteArray())
        return v.stamp(e).toByteArray()
    }

    private fun end(off: Long, cd: Long): ByteArray {
        val n = entries.size.toLong()
        val v = Le()
        if (n >= 0xFFFF || off >= BIG || cd >= BIG) {
            v.u32(0x06064b50).u64(44).u16(45, 45).u32(0, 0).u64(n, n, cd, off)
            v.u32(0x07064b50, 0).u64(off + cd).u32(1)
        }
        val k = minOf(n, 0xFFFF).toInt()
        return v.u32(0x06054b50).u16(0, 0, k, k).u32(minOf(cd, BIG), minOf(off, BIG)).u16(0).toByteArray()
    }

    /** ZIP dari awal. Tiap `read` mengisi buffer sepenuhnya, supaya file kecil tidak jadi banyak paket kecil. */
    inner class Stream : InputStream() {
        private var i = 0
        private var buf = ByteArray(0)
        private var at = 0
        private var file: InputStream? = null
        private var left = 0L
        private val crc = CRC32()
        private val cd = ByteArrayOutputStream()
        private var off = 0L
        private var start = 0L
        private var ended = false

        private fun put(b: ByteArray) { off += b.size; buf = b; at = 0 }

        override fun read(): Int = ByteArray(1).let { if (read(it, 0, 1) < 0) -1 else it[0].toInt() and 0xFF }

        override fun read(b: ByteArray, pos: Int, len: Int): Int {
            var n = 0
            while (n < len) {
                val k = some(b, pos + n, len - n)
                if (k < 0) break
                n += k
            }
            return if (n == 0 && len > 0) -1 else n
        }

        private fun some(b: ByteArray, pos: Int, len: Int): Int {
            while (true) {
                if (at < buf.size) {
                    val n = minOf(len, buf.size - at)
                    System.arraycopy(buf, at, b, pos, n)
                    at += n
                    return n
                }
                val f = file
                if (f != null) {
                    val e = entries[i]
                    if (left > 0) {
                        val n = guard(e.shown) { f.read(b, pos, minOf(len.toLong(), left).toInt()) }
                        if (n <= 0) throw Unreadable("${e.shown}: " + Handlers.tr("file changed", "file berubah"))
                        crc.update(b, pos, n)
                        left -= n
                        off += n
                        return n
                    }
                    close()
                    val c = crc.value
                    crc.reset()
                    central(e, c, start).let { cd.write(it, 0, it.size) }
                    i++
                    put(tail(e, c))
                    continue
                }
                if (i < entries.size) {
                    val e = entries[i]
                    start = off
                    if (e.dir) {
                        central(e, 0, start).let { cd.write(it, 0, it.size) }
                        i++
                    } else {
                        file = guard(e.shown) { e.node.open() }
                        left = e.size
                    }
                    put(local(e))
                    continue
                }
                if (ended) return -1
                ended = true
                val c = cd.toByteArray()
                put(c + end(off, c.size.toLong()))
            }
        }

        override fun close() { try { file?.close() } catch (_: IOException) {}; file = null }
    }

    companion object {
        private const val BIG = 0xFFFFFFFFL

        /** Error dari penyedia file (juga SecurityException dll.) → pesan dengan nama filenya. */
        private fun <T> guard(what: String, f: () -> T): T = try { f() } catch (e: Unreadable) { throw e } catch (e: Exception) {
            throw Unreadable("$what: ${e.message ?: e.javaClass.simpleName}")
        }

        /** Tanggal & jam format DOS, waktu setempat. */
        private fun dosTime(sec: Long): Pair<Int, Int> {
            val c = Calendar.getInstance().apply { timeInMillis = sec * 1000 }
            val y = c.get(Calendar.YEAR)
            if (y < 1980) return 0 to 0x21
            return (c.get(Calendar.HOUR_OF_DAY) shl 11 or (c.get(Calendar.MINUTE) shl 5) or (c.get(Calendar.SECOND) / 2)) to
                (minOf(y - 1980, 127) shl 9 or (c.get(Calendar.MONTH) + 1 shl 5) or c.get(Calendar.DAY_OF_MONTH))
        }

        /**
         * Android membolehkan nama seperti "Jam 12:30.txt" yang ditolak Windows dan flashdisk, dan satu nama
         * terlarang membuat seluruh folder tersimpan sebagai ZIP di penerima. Ganti hurufnya, jangan sampai kembar.
         */
        private fun clean(name: String, used: HashSet<String>): String {
            var s = name.map { if (it in "<>:\"/\\|?*" || it.code < 32) '_' else it }.joinToString("")
            val t = s.trimEnd('.', ' ')
            s = t + "_".repeat(s.length - t.length)
            val stem = s.substringBefore('.').trimEnd().uppercase(java.util.Locale.ROOT)
            if (stem in setOf("CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$") ||
                ((stem.startsWith("COM") || stem.startsWith("LPT")) && stem.length == 4)) s = "_$s"
            if (s.isEmpty()) s = "_"
            val dot = s.lastIndexOf('.').let { if (it <= 0) s.length else it }
            var out = s
            var n = 1
            while (!used.add(out.lowercase(java.util.Locale.ROOT))) out = "${s.substring(0, dot)} (${n++})${s.substring(dot)}"
            return out
        }

        /** Baca daftar isi [root]. [stop] = true → berhenti (dibatalkan). */
        fun scan(root: Node, name: String, stop: () -> Boolean): FolderZip {
            val out = ArrayList<Entry>()
            fun walk(d: Node, prefix: String, depth: Int) {
                if (stop()) throw Unreadable("cancelled")
                if (depth > 100) throw Unreadable("$prefix: too deep")
                out.add(Entry(d, prefix.toByteArray(), 0, d.mtime.coerceIn(0, BIG), true))
                val used = HashSet<String>()
                for (c in guard(prefix) { d.children() }.sortedBy { it.name }) {
                    val path = prefix + clean(c.name, used)
                    if (c.dir) { walk(c, "$path/", depth + 1); continue }
                    if (c.size < 0) throw Unreadable("$path: " + Handlers.tr("size unknown. Save it to this device first.",
                        "ukuran tidak diketahui. Simpan dulu di perangkat ini."))
                    val b = path.toByteArray()
                    if (b.size > 0xFFF0) throw Unreadable("$path: name too long")
                    out.add(Entry(c, b, c.size, c.mtime.coerceIn(0, BIG), false))
                }
            }
            walk(root, "$name/", 0)
            return FolderZip(out)
        }
    }
}
