package id.sandymind.landrop

import android.content.Context
import android.media.MediaScannerConnection
import android.os.Build
import android.provider.Settings
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.Inet4Address
import java.net.NetworkInterface
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList

object Log {
    private var file: File? = null
    fun init(ctx: Context) { file = File(ctx.filesDir, "landrop.log") }
    @Synchronized
    fun w(msg: String) {
        android.util.Log.i("LanDrop", msg)
        val f = file ?: return
        try {
            if (f.length() > 1024 * 1024) f.renameTo(File(f.parentFile, "landrop.old.log"))
            val ts = SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US).format(Date())
            f.appendText("$ts $msg\n")
        } catch (_: Exception) {}
    }
}

data class Peer(val id: String, var name: String, var host: String, var ip: String, var port: Int, var enc: Boolean, var seen: Long, var kind: String = "laptop")

/** Status aplikasi: pengaturan, riwayat pesan/file, perangkat lain. Dipakai server & UI. */
object Core {
    const val HTTP_PORT = 47801
    const val UDP_PORT = 47800
    var version = "1.0.0"
    lateinit var app: Context
    fun hasApp() = ::app.isInitialized
    private val lock = Any()

    var id = ""
    var name = ""
    var key = ""
    var saveDir = ""
    var phoneToken = ""
    val known = HashMap<String, String>()
    private val history = ArrayList<JSONObject>()
    private val peers = HashMap<String, Peer>()
    val listeners = CopyOnWriteArrayList<(String, JSONObject) -> Unit>()
    @Volatile private var started = false

    fun start(ctx: Context) {
        synchronized(lock) {
            if (started) return
            started = true
            app = ctx.applicationContext
            version = try { app.packageManager.getPackageInfo(app.packageName, 0).versionName ?: version } catch (_: Exception) { version }
            Log.init(app)
            load()
        }
        Log.w("start v$version name=$name dir=$saveDir")
        try {
            Http.serve(HTTP_PORT) { Handlers.handle(it) }
        } catch (e: Exception) {
            Log.w("port $HTTP_PORT bind failed: ${e.message}")
        }
        Discovery.start()
        Updater.schedule()
        Usb.watch()
        Mover.kick()
    }

    fun newId(): String = UUID.randomUUID().toString().replace("-", "")
    fun now() = System.currentTimeMillis()

    /** Jenis perangkat, mis. "TCL Smart TV Pro". */
    fun hostLabel(): String {
        val m = Build.MODEL.replace('_', ' ')
        return if (m.startsWith(Build.MANUFACTURER, true)) m else "${Build.MANUFACTURER} $m"
    }

    /** TV (Android TV / Google TV) atau HP? Menentukan tampilan, folder default & layanan latar. */
    val isTv: Boolean by lazy {
        val ui = app.getSystemService(android.app.UiModeManager::class.java)
        ui?.currentModeType == android.content.res.Configuration.UI_MODE_TYPE_TELEVISION ||
            app.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_LEANBACK)
    }
    val kind get() = if (isTv) "tv" else "phone"

    /** Nama default: nama perangkat di pengaturan Android (TV: "Living Room" → "TV Living Room"). */
    private fun defaultName(): String {
        val dn = try { Settings.Global.getString(app.contentResolver, "device_name") } catch (_: Exception) { null }
        val n = dn?.trim().orEmpty().ifEmpty { return hostLabel() }
        return if (!isTv || n.contains("TV", true)) n else "TV $n"
    }

    fun defaultSaveDir(): String = File(android.os.Environment.getExternalStoragePublicDirectory(
        if (isTv) android.os.Environment.DIRECTORY_MOVIES else android.os.Environment.DIRECTORY_DOWNLOADS), "LanDrop").absolutePath

    private fun cfgFile() = File(app.filesDir, "config.json")
    private fun histFile() = File(app.filesDir, "history.json")

    private fun load() {
        val c = try { JSONObject(cfgFile().readText()) } catch (_: Exception) { JSONObject() }
        id = c.optString("id").ifEmpty { newId() }
        name = c.optString("name").ifEmpty { defaultName() }
        key = c.optString("key")
        saveDir = c.optString("save_dir").ifEmpty { defaultSaveDir() }
        phoneToken = c.optString("phone_token").ifEmpty { newId() }
        c.optJSONObject("known")?.let { k -> k.keys().forEach { known[it] = k.getString(it) } }
        Guard.load(c)
        var rescued = false
        try {
            val h = JSONArray(histFile().readText())
            for (i in 0 until h.length()) {
                val m = h.getJSONObject(i)
                // transfer yang terputus saat aplikasi ditutup
                if (m.optString("status") in Cancel.ACTIVE) m.put("status", "failed")
                if (Folder.rescue(m)) rescued = true
                history.add(m)
            }
        } catch (_: Exception) {}
        if (rescued) saveHistory()
        saveCfg()
    }

    fun saveCfg() {
        val c = synchronized(lock) {
            JSONObject().put("id", id).put("name", name).put("key", key).put("save_dir", saveDir)
                .put("phone_token", phoneToken).put("known", JSONObject(known as Map<*, *>)).put("blocked", Guard.json()).put("ask_new", Guard.askNew).put("trusted", Guard.trustedJson())
        }
        writeAtomic(cfgFile(), c.toString(1))
    }

    private val histLock = Any() // beberapa transfer bisa menyimpan bersamaan
    private fun saveHistory() {
        synchronized(histLock) {
            val a = synchronized(lock) { JSONArray(history.map { JSONObject(it.toString()) }) }
            writeAtomic(histFile(), a.toString())
        }
    }

    private fun writeAtomic(f: File, text: String) {
        try {
            val tmp = File(f.parentFile, f.name + ".tmp")
            tmp.writeText(text)
            tmp.renameTo(f)
        } catch (e: Exception) {
            Log.w("save ${f.name} failed: ${e.message}")
        }
    }

    fun auth() = hex(Secure.sha256("auth:$key".toByteArray()))
    fun keyTag() = hex(Secure.sha256("tag:$key".toByteArray())).substring(0, 12)
    fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    fun emit(event: String, data: JSONObject) {
        for (l in listeners) try { l(event, data) } catch (_: Exception) {}
        Phone.onEvent(event, data)
        if (event == "received" || event == "text") try { Popup.onEvent(event, data) } catch (_: Exception) {}
    }

    // ------------------------------------------------------------ riwayat
    fun addMsg(m: JSONObject) {
        synchronized(lock) {
            history.add(m)
            while (history.size > 1000) history.removeAt(0)
        }
        saveHistory()
        emit("msg", m)
    }

    fun findMsg(id: String): JSONObject? = synchronized(lock) { history.lastOrNull { it.optString("id") == id }?.let { JSONObject(it.toString()) } }

    fun updateMsg(id: String, f: (JSONObject) -> Unit) {
        val m = synchronized(lock) { history.lastOrNull { it.optString("id") == id }?.also(f)?.let { JSONObject(it.toString()) } } ?: return
        saveHistory()
        emit("msg", m)
    }

    fun setStatus(id: String, status: String, error: String? = null) = updateMsg(id) {
        if (it.optString("status") != "cancelled") { // batal itu final
            it.put("status", status)
            if (error != null) it.put("error", error) else it.remove("error")
        }
    }

    /** Hapus satu percakapan (file yang sudah diterima tetap ada). Transfer yang berjalan dibatalkan dulu. */
    fun clearChat(pid: String) {
        Cancel.cancelAll(pid)
        synchronized(lock) {
            // file yang masih dipindah ke flashdisk jangan sampai kehilangan catatannya
            history.removeAll { it.optString("peer") == pid && !it.has("dest") }
            if (peers[pid] == null) known.remove(pid)
        }
        saveHistory()
        saveCfg()
        emit("cleared", JSONObject().put("peer", pid))
    }

    fun removeMsg(id: String) {
        synchronized(lock) { history.removeAll { it.optString("id") == id } }
        saveHistory()
        emit("removed", JSONObject().put("id", id))
    }

    fun historyFor(peer: String?, limit: Int): List<JSONObject> = synchronized(lock) {
        history.filter { peer == null || it.optString("peer") == peer }.takeLast(limit).map { JSONObject(it.toString()) }
    }

    /** File selesai diterima: ganti nama .part, daftarkan ke galeri/pemutar TV. */
    fun finishReceived(mid: String, pid: String, part: File, path: File) {
        val m = findMsg(mid)
        if (m != null && Folder.isFolder(m) && !m.has("dest")) {
            val out = Folder.finish(mid, pid, part, path)
            setStatus(mid, "received")
            if (out.isFile) MediaScannerConnection.scanFile(app, arrayOf(out.absolutePath), null, null)
            Log.w("received folder ${out.name} from ${label(pid)}")
            emit("received", JSONObject().put("id", mid).put("name", out.name).put("from", label(pid)).put("peer", pid))
            return
        }
        // folder untuk flashdisk: ZIP-nya singgah dulu, Mover membongkarnya langsung ke flashdisk
        if (!part.renameTo(path)) throw java.io.IOException("rename failed")
        setStatus(mid, "received")
        if (m?.has("dest") == true) Mover.kick() // singgah di memori TV, pindah ke flashdisk
        else MediaScannerConnection.scanFile(app, arrayOf(path.absolutePath), null, null)
        Log.w("received ${path.name} (${path.length()} bytes) from ${label(pid)}")
        emit("received", JSONObject().put("id", mid).put("name", path.name).put("from", label(pid)).put("peer", pid))
    }

    // ------------------------------------------------------------ perangkat
    fun label(pid: String): String = synchronized(lock) { peers[pid]?.name ?: known[pid] ?: if (Phone.isPhone(pid)) "HP" else pid.take(8) }

    fun hasHistoryWith(pid: String) = synchronized(lock) { history.any { it.optString("peer") == pid } }

    fun forgetPeer(pid: String) {
        synchronized(lock) { peers.remove(pid) }
    }

    fun touchPeer(pid: String, name: String, host: String, ip: String, port: Int, enc: Boolean?, kind: String? = null) {
        if (Guard.isBlocked(pid)) return
        var isNew = false
        synchronized(lock) {
            val p = peers[pid]
            if (p == null) {
                isNew = true
                peers[pid] = Peer(pid, name, host, ip, port, enc ?: false, now(), kind ?: "laptop")
            } else {
                p.name = name; p.host = host; p.ip = ip; p.port = port; p.seen = now()
                if (kind != null) p.kind = kind
                if (enc == true) p.enc = true
            }
            if (name.isNotEmpty() && known[pid] != name) known[pid] = name
        }
        if (isNew) {
            Log.w("peer online: $name ($host) $ip:$port enc=${enc ?: false}")
            saveCfg()
            emit("peers", JSONObject())
        }
    }

    fun expirePeers() {
        val gone = synchronized(lock) {
            val g = peers.values.filter { now() - it.seen > 12_000 }
            g.forEach { peers.remove(it.id) }
            g
        }
        for (p in gone) Log.w("peer offline (no signal for 12s): ${p.name}")
        if (gone.isNotEmpty()) emit("peers", JSONObject())
    }

    fun peerList(): List<Peer> = synchronized(lock) { peers.values.map { it.copy() } }

    // ------------------------------------------------------------ jaringan
    /** IPv4 lokal, diurutkan 192.168.* dulu (sama seperti dialog QR di laptop). */
    fun ips(): List<String> {
        val out = ArrayList<String>()
        try {
            for (ni in NetworkInterface.getNetworkInterfaces()) {
                if (!ni.isUp || ni.isLoopback) continue
                for (a in ni.inetAddresses) if (a is Inet4Address && !a.isLoopbackAddress) out.add(a.hostAddress ?: continue)
            }
        } catch (_: Exception) {}
        fun rank(ip: String) = when { ip.startsWith("192.168.") -> 0; ip.startsWith("10.") -> 1; else -> 2 }
        return out.distinct().sortedBy { rank(it) }
    }

    fun linkUrl(ip: String) = "http://$ip:$HTTP_PORT/m?t=$phoneToken"

    fun saveDirStatus(): String {
        val d = File(saveDir)
        if (!d.exists()) d.mkdirs()
        return when {
            !d.isDirectory -> "missing"
            !d.canWrite() -> "readonly"
            else -> "ok"
        }
    }

    fun stateJson(): JSONObject {
        val ips = ips()
        val files = JSONArray()
        for (m in historyFor(null, 300).asReversed()) {
            m.put("from", label(m.optString("peer")))
            files.put(m)
        }
        val ps = JSONArray()
        for (p in peerList()) ps.put(JSONObject().put("id", p.id).put("name", p.name).put("host", p.host).put("ip", p.ip).put("kind", p.kind))
        return JSONObject()
            .put("version", version).put("kind", kind).put("name", name).put("host", hostLabel()).put("key", key)
            .put("save_dir", saveDir).put("dir_status", saveDirStatus()).put("usb", Usb.status())
            .put("ips", JSONArray(ips)).put("link", if (ips.isEmpty()) "" else linkUrl(ips[0]))
            .put("history", files).put("peers", ps).put("phones", JSONArray(Phone.online())).put("blocked", Guard.list()).put("ask_new", Guard.askNew).put("asking", Guard.pendingJson())
    }
}
