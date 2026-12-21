package id.sandymind.landrop

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlin.concurrent.thread

/**
 * Update otomatis dari GitHub Releases (tag "android-vX.Y.Z", aset .apk).
 * HP: dicek saat aplikasi dibuka. TV: juga dicek berkala oleh layanan, lalu muncul kartu.
 */
object Updater {
    private const val API = "https://api.github.com/repos/sandymind/landrop/releases?per_page=15"
    private const val EVERY_MS = 12 * 3600_000L

    /** Hasil cek terakhir: {current, latest, newer, url, size, notes, page} */
    @Volatile var info: JSONObject? = null
    @Volatile var downloading = false
    @Volatile private var pendingApk: File? = null

    private fun prefs() = Core.app.getSharedPreferences("update", Context.MODE_PRIVATE)

    /** "1.10.2" > "1.9.9" */
    fun newer(a: String, b: String): Boolean {
        val x = a.split('.', '-', '+').map { it.toIntOrNull() ?: 0 }
        val y = b.split('.', '-', '+').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(x.size, y.size)) {
            val d = x.getOrElse(i) { 0 } - y.getOrElse(i) { 0 }
            if (d != 0) return d > 0
        }
        return false
    }

    private fun get(url: String): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 30_000
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "LanDrop-Android")
            setRequestProperty("Accept", "application/vnd.github+json")
        }

    /** Cek ke GitHub (blocking). Mengembalikan info dan memancarkan event "update". */
    fun check(): JSONObject {
        val out = JSONObject().put("current", Core.version).put("newer", false)
        try {
            val c = get(API)
            if (c.responseCode != 200) throw Exception("HTTP ${c.responseCode}")
            val arr = JSONArray(c.inputStream.bufferedReader().use { it.readText() })
            for (i in 0 until arr.length()) {
                val r = arr.getJSONObject(i)
                val tag = r.optString("tag_name")
                if (!tag.startsWith("android-v") || r.optBoolean("draft") || r.optBoolean("prerelease")) continue
                val assets = r.optJSONArray("assets") ?: continue
                val apk = (0 until assets.length()).map { assets.getJSONObject(it) }
                    .firstOrNull { it.optString("name").endsWith(".apk") } ?: continue
                val v = tag.removePrefix("android-v")
                out.put("latest", v).put("url", apk.optString("browser_download_url")).put("size", apk.optLong("size"))
                    .put("notes", r.optString("body")).put("page", r.optString("html_url"))
                    .put("newer", newer(v, Core.version))
                break
            }
            prefs().edit().putLong("checked", System.currentTimeMillis()).apply()
            Log.w("update check: current ${Core.version}, latest ${out.optString("latest", "?")}")
        } catch (e: Exception) {
            out.put("error", e.message ?: "error")
            Log.w("update check failed: ${e.message}")
        }
        info = out
        Core.emit("update", out)
        return out
    }

    /** Sudah ditawarkan untuk versi ini hari ini? (supaya tidak menagih setiap kali dibuka) */
    fun shouldPrompt(v: String): Boolean {
        val p = prefs()
        return !(p.getString("prompted", "") == v && System.currentTimeMillis() - p.getLong("promptedAt", 0) < 24 * 3600_000L)
    }

    fun markPrompted(v: String) = prefs().edit().putString("prompted", v).putLong("promptedAt", System.currentTimeMillis()).apply()

    /** TV: cek 1 menit setelah layanan hidup, lalu tiap 12 jam; kartu muncul jika ada versi baru. */
    fun schedule() {
        if (!Core.isTv) return
        thread(isDaemon = true, name = "updater") {
            Thread.sleep(60_000)
            while (true) {
                if (System.currentTimeMillis() - prefs().getLong("checked", 0) > EVERY_MS - 60_000) {
                    val r = check()
                    val v = r.optString("latest")
                    if (r.optBoolean("newer") && shouldPrompt(v)) {
                        markPrompted(v)
                        Popup.update(v)
                    }
                }
                Thread.sleep(3600_000)
            }
        }
    }

    /** Unduh APK (progres lewat event "update_progress"), lalu buka pemasang. */
    fun download(ctx: Context) {
        val i = info ?: return
        if (downloading || !i.optBoolean("newer")) return
        downloading = true
        thread(isDaemon = true, name = "update-dl") {
            val dir = File(ctx.cacheDir, "update").apply { mkdirs(); listFiles()?.forEach { it.delete() } }
            val f = File(dir, "LanDrop-${i.optString("latest")}.apk")
            try {
                val c = get(i.optString("url"))
                c.setRequestProperty("Accept", "application/octet-stream")
                if (c.responseCode != 200) throw Exception("HTTP ${c.responseCode}")
                val total = c.contentLengthLong.takeIf { it > 0 } ?: i.optLong("size")
                var done = 0L
                var last = 0L
                c.inputStream.use { inp ->
                    f.outputStream().use { o ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = inp.read(buf)
                            if (n < 0) break
                            o.write(buf, 0, n)
                            done += n
                            val now = System.currentTimeMillis()
                            if (now - last > 250) {
                                last = now
                                Core.emit("update_progress", JSONObject().put("done", done).put("total", total))
                            }
                        }
                    }
                }
                if (total > 0 && done != total) throw Exception("incomplete download ($done of $total)")
                Core.emit("update_progress", JSONObject().put("done", done).put("total", total).put("ready", true))
                Log.w("update downloaded: ${f.name} ($done bytes)")
                install(ctx, f)
            } catch (e: Exception) {
                f.delete()
                Log.w("update download failed: ${e.message}")
                Core.emit("update_progress", JSONObject().put("error", e.message ?: "error"))
            } finally {
                downloading = false
            }
        }
    }

    /** Buka pemasang Android. Jika izin "pasang aplikasi tak dikenal" belum ada, buka pengaturannya dulu. */
    fun install(ctx: Context, f: File) {
        if (Build.VERSION.SDK_INT >= 26 && !ctx.packageManager.canRequestPackageInstalls()) {
            pendingApk = f
            Core.emit("update_progress", JSONObject().put("perm", true))
            try {
                ctx.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (e: Exception) {
                Log.w("unknown-sources settings not available: ${e.message}")
                Core.emit("update_progress", JSONObject().put("error", "perm"))
            }
            return
        }
        pendingApk = null
        val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", f)
        ctx.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** Kembali dari pengaturan izin: lanjutkan pemasangan. */
    fun resume(ctx: Context) {
        val f = pendingApk ?: return
        if (Build.VERSION.SDK_INT >= 26 && !ctx.packageManager.canRequestPackageInstalls()) return
        if (f.isFile) install(ctx, f) else pendingApk = null
    }
}
