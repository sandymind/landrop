package id.sandymind.landrop

import org.json.JSONArray
import org.json.JSONObject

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
    }

    fun json(): JSONObject = synchronized(Core) { JSONObject(blocked as Map<*, *>) }

    fun list(): JSONArray = synchronized(Core) {
        JSONArray(blocked.map { (id, name) -> JSONObject().put("id", id).put("name", name) })
    }

    fun block(pid: String) {
        if (pid.isEmpty() || pid == Core.id) return
        val name = Core.label(pid)
        synchronized(Core) { blocked[pid] = name }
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
