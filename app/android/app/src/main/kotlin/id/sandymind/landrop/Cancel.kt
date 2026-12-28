package id.sandymind.landrop

import org.json.JSONObject
import java.io.File
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/**
 * Membatalkan transfer, dari pengirim maupun penerima (sama dengan rust/src/cancel.rs).
 * Perangkat lain diberi tahu lewat POST /peer/file-cancel {id}. Versi lama tidak mengenal rute itu:
 * koneksinya diputus, dan kalau ia mencoba melanjutkan, dijawab 410.
 */
object Cancel {
    val ACTIVE = setOf("waiting", "sending", "receiving")
    private val flags = ConcurrentHashMap.newKeySet<String>()
    private val socks = ConcurrentHashMap<String, Socket>()

    val byPeerMsg get() = Handlers.tr("Cancelled by the other device", "Dibatalkan oleh perangkat lain")

    fun isCancelled(mid: String) = flags.contains(mid)

    /** Koneksi kirim yang sedang berjalan; diputus saat dibatalkan. */
    fun <T> guard(mid: String, s: Socket, f: () -> T): T {
        socks[mid] = s
        try { return f() } finally { socks.remove(mid, s) }
    }

    /** Tidur yang langsung selesai kalau dibatalkan. */
    fun sleep(mid: String, ms: Long) {
        val end = System.currentTimeMillis() + ms
        while (System.currentTimeMillis() < end && !isCancelled(mid)) Thread.sleep(200)
    }

    /** Tandai batal di perangkat ini; mengembalikan status lama, atau null kalau sudah tidak berjalan. */
    fun stop(mid: String, byPeer: Boolean): String? {
        var was: String? = null
        var dir = ""
        var path = ""
        Core.updateMsg(mid) {
            val s = it.optString("status")
            // pengirim memutus koneksi dulu, kabar batalnya menyusul: di sini statusnya sudah "failed"
            val cutOff = byPeer && s == "failed" && it.optString("dir") == "in"
            if (s in ACTIVE || cutOff) {
                was = s
                dir = it.optString("dir")
                path = it.optString("path")
                flags.add(mid)
                it.put("status", "cancelled").remove("error")
                it.remove("retry")
                if (byPeer) it.put("by_peer", true)
            }
        }
        if (was == null) return null
        socks[mid]?.let { s -> thread(isDaemon = true) { try { s.close() } catch (_: Exception) {} } }
        if (dir == "in" && path.isNotEmpty()) Handlers.partOf(File(path)).delete()
        Log.w("transfer cancelled ${if (byPeer) "by the other device" else "here"}: ${path.substringAfterLast('/').ifEmpty { mid.take(8) }}")
        return was
    }

    /** Tombol Batal di layar. */
    fun cancel(mid: String): Boolean {
        val was = stop(mid, false) ?: return false
        if (was != "waiting") Core.findMsg(mid)?.let { Sender.tellCancel(it.optString("peer"), mid) }
        return true
    }

    /** Batalkan semua di satu percakapan (null = semua perangkat); yang menunggu dulu supaya tidak sempat mulai. */
    fun cancelAll(peer: String?): Int = Core.historyFor(peer, 1000)
        .filter { it.optString("type") == "file" && it.optString("status") in ACTIVE }
        .sortedBy { it.optString("status") != "waiting" }
        .count { cancel(it.optString("id")) }

    /** POST /peer/file-cancel {id} */
    fun fromPeer(req: Req) {
        val pid = req.header("X-From")
        val id = req.json().optString("id")
        val m = Core.findMsg(id)
        if (m != null) {
            if (m.optString("peer") != pid) return req.fail(403, "peer")
            stop(id, true)
        }
        req.sendJson(JSONObject().put("ok", true))
    }
}
