package id.sandymind.landrop

import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * Blokir pengirim + anti-banjir.
 * - Perangkat yang diblokir: semua kiriman ditolak (403) sebelum ada data disimpan, tidak muncul di daftar.
 * - Banjir: lebih dari [LIMIT] kiriman baru dalam 1 menit dari satu pengirim → ditolak sementara (429).
 */
object Guard {
    const val LIMIT = 30
    private const val WINDOW_MS = 60_000L
    val blocked = LinkedHashMap<String, String>() // id → nama saat diblokir
    private val recent = HashMap<String, ArrayDeque<Long>>()

    fun isBlocked(pid: String) = pid.isNotEmpty() && synchronized(Core) { blocked.containsKey(pid) }

    fun load(c: JSONObject) {
        c.optJSONObject("blocked")?.let { b -> b.keys().forEach { blocked[it] = b.getString(it) } }
        askNew = c.optBoolean("ask_new", false)
        c.optJSONArray("trusted")?.let { a -> for (i in 0 until a.length()) trusted.add(a.getString(i)) }
    }

    // ------------------------------------------------------------ tanya dulu
    /** Perangkat yang belum pernah berkirim harus diizinkan dulu (opsional, Pengaturan). */
    @Volatile var askNew = false
    val trusted = LinkedHashSet<String>()
    private class Pending { val latch = CountDownLatch(1); @Volatile var allow: Boolean? = null }
    private val pending = HashMap<String, Pending>()
    private const val ASK_MS = 120_000L

    fun trustedJson(): JSONArray = synchronized(Core) { JSONArray(trusted.toList()) }

    fun isTrusted(pid: String) = synchronized(Core) { trusted.contains(pid) } || Core.hasHistoryWith(pid)

    val pendingMsg get() = Handlers.tr("Waiting for the receiver to allow this device. Send again after they accept.",
        "Menunggu izin penerima. Kirim ulang setelah diizinkan.")

    /**
     * Kiriman pertama dari perangkat baru: tanya penerima, tunggu jawaban maks [waitMs]
     * (pengirim aplikasi menunggu ~15 detik; HP lewat browser bisa lebih lama).
     * null = boleh lanjut.
     */
    fun ask(pid: String, what: String, waitMs: Long): Pair<Int, String>? {
        if (!askNew || pid.isEmpty() || isTrusted(pid)) return null
        var fresh = false
        val p = synchronized(pending) {
            pending[pid] ?: Pending().also { pending[pid] = it; fresh = true }
        }
        if (fresh) {
            val from = Core.label(pid)
            Log.w("ask: $from ($pid) wants to send, waiting for the user")
            Core.emit("ask", JSONObject().put("peer", pid).put("from", from).put("what", what))
            Popup.ask(pid, from, what)
            thread(isDaemon = true) {
                Thread.sleep(ASK_MS)
                val expired = synchronized(pending) { if (pending[pid] === p) { pending.remove(pid); true } else false }
                if (expired) { Log.w("ask: no answer for ${Core.label(pid)}"); done(pid) }
            }
        }
        p.latch.await(waitMs, TimeUnit.MILLISECONDS)
        return when (p.allow) {
            true -> null
            false -> 403 to blockedMsg
            null -> 403 to pendingMsg
        }
    }

    fun answer(pid: String, allow: Boolean) {
        val p = synchronized(pending) { pending.remove(pid) }
        if (allow) {
            synchronized(Core) { trusted.add(pid) }
            Core.saveCfg()
        }
        Log.w("ask: ${Core.label(pid)} ${if (allow) "allowed" else "declined"}")
        p?.let { it.allow = allow; it.latch.countDown() }
        done(pid)
    }

    private fun done(pid: String) {
        Popup.askDone(pid)
        Core.emit("ask_done", JSONObject().put("peer", pid))
    }

    fun pendingJson(): JSONArray = synchronized(pending) {
        JSONArray(pending.keys.map { JSONObject().put("peer", it).put("from", Core.label(it)) })
    }

    fun json(): JSONObject = synchronized(Core) { JSONObject(blocked as Map<*, *>) }

    fun list(): JSONArray = synchronized(Core) {
        JSONArray(blocked.map { (id, name) -> JSONObject().put("id", id).put("name", name) })
    }

    fun block(pid: String) {
        if (pid.isEmpty() || pid == Core.id) return
        val name = Core.label(pid)
        synchronized(Core) { blocked[pid] = name; trusted.remove(pid) }
        Core.forgetPeer(pid)
        Phone.kick(pid)
        Core.saveCfg()
        Log.w("blocked $name ($pid)")
        Core.emit("peers", JSONObject())
    }

    fun unblock(pid: String) {
        val name = synchronized(Core) { blocked.remove(pid) } ?: return
        Core.saveCfg()
        Log.w("unblocked $name ($pid)")
        Core.emit("peers", JSONObject())
    }

    val blockedMsg get() = Handlers.tr("Blocked by the receiver", "Ditolak oleh penerima")
    val floodMsg get() = Handlers.tr("Too many files at once, wait a minute", "Terlalu banyak kiriman, tunggu 1 menit")

    /** Kiriman baru (file/teks): null = boleh; selain itu (kode, pesan). */
    fun admit(pid: String): Pair<Int, String>? {
        if (isBlocked(pid)) return 403 to blockedMsg
        val now = System.currentTimeMillis()
        synchronized(recent) {
            val q = recent.getOrPut(pid) { ArrayDeque() }
            while (q.isNotEmpty() && now - q.first() > WINDOW_MS) q.removeFirst()
            if (q.size >= LIMIT) {
                if (q.size == LIMIT) { q.addLast(now); Log.w("flood from ${Core.label(pid)}: over $LIMIT items/min, refusing") }
                return 429 to floodMsg
            }
            q.addLast(now)
        }
        return null
    }
}
