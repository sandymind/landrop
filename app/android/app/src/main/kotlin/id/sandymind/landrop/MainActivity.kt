package id.sandymind.landrop

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.StatFs
import android.os.storage.StorageManager
import android.provider.Settings
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodChannel
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class MainActivity : FlutterActivity() {
    private val main = Handler(Looper.getMainLooper())
    private var sink: EventChannel.EventSink? = null
    private val listener: (String, JSONObject) -> Unit = { ev, data ->
        val s = JSONObject().put("event", ev).put("data", data).toString()
        main.post { sink?.success(s) }
    }

    override fun configureFlutterEngine(engine: FlutterEngine) {
        super.configureFlutterEngine(engine)
        LanDropService.start(this)
        Core.start(this)
        Core.listeners.add(listener)
        EventChannel(engine.dartExecutor.binaryMessenger, "landrop/events").setStreamHandler(object : EventChannel.StreamHandler {
            override fun onListen(args: Any?, s: EventChannel.EventSink) { sink = s }
            override fun onCancel(args: Any?) { sink = null }
        })
        MethodChannel(engine.dartExecutor.binaryMessenger, "landrop/core").setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "state" -> result.success(Core.stateJson().put("all_files", hasAllFiles()).toString())
                    "volumes" -> result.success(volumes().toString())
                    "dirs" -> result.success(dirs(call.argument<String>("path")!!).toString())
                    "mkdir" -> {
                        val f = File(call.argument<String>("path")!!, Handlers.safeName(call.argument<String>("name")!!))
                        result.success(f.mkdirs() || f.isDirectory)
                    }
                    "setSaveDir" -> { Core.saveDir = call.argument<String>("path")!!; Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(Core.saveDirStatus()) }
                    "setName" -> { Core.name = call.argument<String>("name")!!.trim().take(60).ifEmpty { Core.name }; Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "setKey" -> { Core.key = call.argument<String>("key")!!.trim(); Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "resetLink" -> { Core.phoneToken = Core.newId(); Core.saveCfg(); Phone.kickAll(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "open" -> result.success(open(call.argument<String>("id")!!))
                    "delete" -> {
                        val id = call.argument<String>("id")!!
                        val m = Core.findMsg(id)
                        if (call.argument<Boolean>("file") == true) m?.optString("path")?.takeIf { it.isNotEmpty() }?.let { File(it).delete(); Handlers.partOf(File(it)).delete() }
                        Core.removeMsg(id)
                        result.success(true)
                    }
                    "requestAllFiles" -> result.success(requestAllFiles())
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("err", e.message, null)
            }
        }
    }

    override fun onDestroy() {
        Core.listeners.remove(listener)
        super.onDestroy()
    }

    private fun hasAllFiles() = Build.VERSION.SDK_INT < 30 || Environment.isExternalStorageManager()

    private fun requestAllFiles(): Boolean {
        if (hasAllFiles()) return true
        for (i in listOf(
            Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")),
            Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
        )) {
            try { startActivity(i); return false } catch (_: Exception) {}
        }
        return false
    }

    /** Penyimpanan: memori TV + flashdisk/HDD yang terpasang. */
    private fun volumes(): JSONArray {
        val out = JSONArray()
        val sm = getSystemService(StorageManager::class.java)
        val seen = HashSet<String>()
        if (Build.VERSION.SDK_INT >= 30) {
            for (v in sm.storageVolumes) {
                val dir = v.directory ?: continue
                if (!seen.add(dir.absolutePath)) continue
                out.put(vol(dir, v.getDescription(this), v.isRemovable))
            }
        }
        val internal = Environment.getExternalStorageDirectory()
        if (seen.add(internal.absolutePath)) out.put(vol(internal, "Internal", false))
        File("/storage").listFiles()?.forEach { d ->
            if (d.name != "emulated" && d.name != "self" && d.isDirectory && seen.add(d.absolutePath)) out.put(vol(d, "USB ${d.name}", true))
        }
        return out
    }

    private fun vol(dir: File, label: String, removable: Boolean): JSONObject {
        val (free, total) = try { StatFs(dir.path).let { it.availableBytes to it.totalBytes } } catch (_: Exception) { 0L to 0L }
        return JSONObject().put("path", dir.absolutePath).put("label", label).put("removable", removable)
            .put("free", free).put("total", total).put("writable", dir.canWrite())
    }

    private fun dirs(path: String): JSONArray {
        val out = JSONArray()
        File(path).listFiles()?.filter { it.isDirectory && !it.name.startsWith(".") }?.sortedBy { it.name.lowercase() }?.forEach {
            out.put(JSONObject().put("name", it.name).put("path", it.absolutePath))
        }
        return out
    }

    private fun open(id: String): String {
        val m = Core.findMsg(id) ?: return "missing"
        val f = File(m.optString("path"))
        if (!f.isFile) return "missing"
        val uri = FileProvider.getUriForFile(this, "$packageName.files", f)
        val i = Intent(Intent.ACTION_VIEW).setDataAndType(uri, m.optString("mime", Handlers.mimeOf(f.name)))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return try { startActivity(i); "ok" } catch (e: Exception) { "noapp" }
    }
}
