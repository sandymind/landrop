package id.sandymind.landrop

import android.content.Context
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbManager
import android.os.Environment
import android.os.PowerManager
import android.os.storage.StorageManager
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

/**
 * TV: folder simpan ada di flashdisk, tapi flashdisknya bermasalah? Beri tahu di layar.
 * Kasus nyata: MX Player mengambil alih USB langsung → flashdisk tercolok tapi tidak di-mount Android.
 */
object Usb {
    private const val EVERY_MS = 5_000L
    /** Harus sama sekian kali cek berturut-turut (mount + fsck butuh beberapa detik, juga saat TV baru menyala). */
    private const val STEADY = 4

    /**
     * "" = baik / folder simpan bukan di flashdisk, "unreadable" = tercolok tapi tidak terbaca Android,
     * "other" = yang terpasang flashdisk lain, "missing" = tidak tercolok.
     */
    fun status(): String {
        if (!Core.isTv || !Mover.isRemovable(File(Core.saveDir)) || Core.saveDirStatus() != "missing") return ""
        return when {
            removableMounted() -> "other"
            attached() -> "unreadable"
            else -> "missing"
        }
    }

    private fun removableMounted() = try {
        Core.app.getSystemService(StorageManager::class.java).storageVolumes.any {
            it.isRemovable && (it.state == Environment.MEDIA_MOUNTED || it.state == Environment.MEDIA_MOUNTED_READ_ONLY)
        }
    } catch (_: Exception) { false }

    /** Ada perangkat USB mass storage (kelas 8) di port, terbaca atau tidak? */
    private fun attached() = try {
        val um = Core.app.getSystemService(Context.USB_SERVICE) as UsbManager
        um.deviceList.values.any { d ->
            (0 until d.interfaceCount).any { d.getInterface(it).interfaceClass == UsbConstants.USB_CLASS_MASS_STORAGE }
        }
    } catch (_: Exception) { false }

    fun watch() {
        if (!Core.isTv) return
        thread(isDaemon = true, name = "usb") {
            var last: String? = null
            var same = 0
            var settled: String? = null // status mantap terakhir
            var pending = ""            // kartu yang belum sempat tampil (layar mati / ada kartu lain)
            while (true) {
                try {
                    val s = status()
                    if (s == last) same++ else { last = s; same = 1 }
                    if (s.isEmpty() && settled != "") {
                        // pulih: tidak perlu menunggu, langsung pindahkan file yang singgah di memori TV
                        if (settled != null) {
                            Log.w("flash drive ok again")
                            Popup.usbDone()
                            Mover.kick()
                            Core.emit("cfg", JSONObject())
                        }
                        settled = ""
                        pending = ""
                    } else if (s.isNotEmpty() && same >= STEADY && s != settled) {
                        Log.w("flash drive problem: $s (${Core.saveDir})")
                        // sejak LanDrop menyala memang tidak dicolok: cukup spanduk di aplikasi, jangan menyela tontonan
                        pending = if (s == "missing" && settled == null) "" else s
                        settled = s
                        Core.emit("cfg", JSONObject())
                    }
                    if (pending.isNotEmpty() && pending == s && awake() && Popup.usb(s)) pending = ""
                } catch (e: Exception) {
                    Log.w("usb check failed: ${e.message}")
                }
                Thread.sleep(EVERY_MS)
            }
        }
    }

    private fun awake() = Core.app.getSystemService(PowerManager::class.java).isInteractive
}
