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
    /** Dibuka dari kartu "Pembaruan tersedia" di TV: langsung tawarkan. */
    @Volatile private var wantUpdate = false
    private val listener: (String, JSONObject) -> Unit = { ev, data ->
        val s = JSONObject().put("event", ev).put("data", data).toString()
        main.post { sink?.success(s) }
    }

    override fun configureFlutterEngine(engine: FlutterEngine) {
        super.configureFlutterEngine(engine)
        Core.start(this)
        if (Core.isTv) LanDropService.start(this)
        takeShare(intent)
        takePlay(intent)
        if (intent?.getBooleanExtra("update", false) == true) wantUpdate = true
        Core.listeners.add(listener)
        EventChannel(engine.dartExecutor.binaryMessenger, "landrop/events").setStreamHandler(object : EventChannel.StreamHandler {
            override fun onListen(args: Any?, s: EventChannel.EventSink) { sink = s }
            override fun onCancel(args: Any?) { sink = null }
        })
        MethodChannel(engine.dartExecutor.binaryMessenger, "landrop/core").setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "state" -> result.success(Core.stateJson().put("all_files", hasAllFiles()).put("overlay", Popup.canOverlay(this)).toString())
                    "requestOverlay" -> result.success(requestOverlay())
                    "answer" -> { Guard.answer(call.argument<String>("id")!!, call.argument<Boolean>("allow") == true); result.success(true) }
                    "setAskNew" -> {
                        Guard.askNew = call.argument<Boolean>("on") == true
                        Core.saveCfg()
                        Log.w("ask new devices: ${Guard.askNew}")
                        result.success(true)
                    }
                    "block" -> { Guard.block(call.argument<String>("id")!!); result.success(true) }
                    "unblock" -> { Guard.unblock(call.argument<String>("id")!!); result.success(true) }
                    "volumes" -> result.success(volumes().toString())
                    "dirs" -> result.success(dirs(call.argument<String>("path")!!).toString())
                    "files" -> {
                        val p = call.argument<String>("path")!!
                        Thread { // flashdisk bisa lambat
                            val r = try { files(p)?.toString() } catch (_: Exception) { null }
                            runOnUiThread { result.success(r) }
                        }.start()
                    }
                    "mkdir" -> {
                        val f = File(call.argument<String>("path")!!, Handlers.safeName(call.argument<String>("name")!!))
                        result.success(f.mkdirs() || f.isDirectory)
                    }
                    "setSaveDir" -> { Core.saveDir = call.argument<String>("path")!!; Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(Core.saveDirStatus()) }
                    "setName" -> { Core.name = call.argument<String>("name")!!.trim().take(60).ifEmpty { Core.name }; Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "setKey" -> { Core.key = call.argument<String>("key")!!.trim(); Core.saveCfg(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "resetLink" -> { Core.phoneToken = Core.newId(); Core.saveCfg(); Phone.kickAll(); Core.emit("cfg", JSONObject()); result.success(true) }
                    "saveAsset" -> result.success(saveAsset(call.argument<String>("asset")!!, call.argument<String>("name")!!))
                    "checkUpdate" -> {
                        val manual = call.argument<Boolean>("manual") == true
                        Thread {
                            val r = Updater.check()
                            val v = r.optString("latest")
                            val prompt = r.optBoolean("newer") && (manual || wantUpdate || Updater.shouldPrompt(v))
                            if (prompt && !manual) Updater.markPrompted(v)
                            wantUpdate = false
                            runOnUiThread { result.success(r.put("prompt", prompt).toString()) }
                        }.start()
                    }
                    "downloadUpdate" -> { Updater.download(this); result.success(true) }
                    "openUrl" -> result.success(try {
                        startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(call.argument<String>("url")!!))
                            .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
                        true
                    } catch (e: Exception) { false })
                    "open" -> result.success(Popup.open(this, call.argument<String>("id")!!))
                    "openPath" -> result.success(Popup.openFile(this, File(call.argument<String>("path")!!), ""))
                    "clearChat" -> {
                        val id = call.argument<String>("peer")!!
                        Thread { Core.clearChat(id); runOnUiThread { result.success(true) } }.start()
                    }
                    "cancel" -> { Cancel.cancel(call.argument<String>("id")!!); result.success(true) }
                    "cancelAll" -> result.success(Cancel.cancelAll(call.argument<String>("peer")))
                    "delete" -> {
                        val id = call.argument<String>("id")!!
                        val m = Core.findMsg(id)
                        if (call.argument<Boolean>("file") == true) m?.optString("path")?.takeIf { it.isNotEmpty() }?.let {
                            val f = File(it)
                            Handlers.partOf(f).delete()
                            // folder: hanya yang memang diterima LanDrop sebagai folder
                            if (f.isDirectory && Folder.isFolder(m)) Thread { f.deleteRecursively() }.start() else f.delete()
                        }
                        Core.removeMsg(id)
                        result.success(true)
                    }
                    "requestAllFiles" -> result.success(requestAllFiles())
                    "send" -> {
                        val uris = call.argument<List<String>>("uris")!!.map { Uri.parse(it) }
                        Sender.sendFiles(call.argument<String>("peer")!!, uris)
                        result.success(true)
                    }
                    "sendText" -> { Sender.sendText(call.argument<String>("peer")!!, call.argument<String>("text")!!); result.success(true) }
                    "pick" -> {
                        pickResult?.success(null)
                        pickResult = result
                        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                        try { startActivityForResult(i, PICK) } catch (e: Exception) {
                            try { startActivityForResult(Intent(Intent.ACTION_GET_CONTENT).setType("*/*").addCategory(Intent.CATEGORY_OPENABLE)
                                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true), PICK) } catch (e2: Exception) { pickResult = null; result.success(null) }
                        }
                    }
                    "topDirs" -> result.success(topDirs())
                    "pickFolder" -> {
                        pickResult?.success(null)
                        pickResult = result
                        try { startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                            // mulai di folder pilihan; diabaikan oleh Android 7
                            call.argument<String>("start")?.let {
                                putExtra("android.provider.extra.INITIAL_URI", android.provider.DocumentsContract.buildDocumentUri(
                                    "com.android.externalstorage.documents", "primary:$it"))
                            }
                        }, PICK_DIR) } catch (e: Exception) {
                            pickResult = null
                            result.error("nopicker", e.message, null)
                        }
                    }
                    "shared" -> { result.success(shared?.toString()); shared = null }
                    "kind" -> result.success(Core.kind)
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("err", e.message, null)
            }
        }
    }

    private var pickResult: MethodChannel.Result? = null
    private var shared: JSONArray? = null
    private val PICK = 41
    private val PICK_DIR = 42

    /** File yang dibagikan dari Galeri/aplikasi lain (Share → LanDrop). */
    private fun takeShare(intent: Intent?) {
        if (intent == null) return
        val uris = ArrayList<Uri>()
        when (intent.action) {
            Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                (intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))?.let { uris.add(it) }
                if (uris.isEmpty()) intent.getStringExtra(Intent.EXTRA_TEXT)?.let { t ->
                    shared = JSONArray().put(JSONObject().put("text", t))
                    main.post { sink?.success(JSONObject().put("event", "share").put("data", JSONObject()).toString()) }
                    return
                }
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { uris.addAll(it) }
            }
            else -> return
        }
        if (uris.isEmpty()) return
        shared = describe(uris)
        intent.action = null
        main.post { sink?.success(JSONObject().put("event", "share").put("data", JSONObject()).toString()) }
    }

    private fun describe(uris: List<Uri>): JSONArray {
        val a = JSONArray()
        for (u in uris) {
            val it = Sender.describe(u)
            a.put(JSONObject().put("uri", u.toString()).put("name", it.name).put("size", it.size).put("mime", it.mime))
        }
        return a
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeShare(intent)
        takePlay(intent)
        if (intent.getBooleanExtra("update", false)) {
            wantUpdate = true
            Core.emit("update_prompt", org.json.JSONObject())
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != PICK && requestCode != PICK_DIR) return
        val r = pickResult ?: return
        pickResult = null
        if (requestCode == PICK_DIR) {
            r.success(if (resultCode == RESULT_OK) data?.data?.toString() else null)
            return
        }
        val uris = ArrayList<Uri>()
        data?.clipData?.let { c -> for (i in 0 until c.itemCount) uris.add(c.getItemAt(i).uri) }
        if (uris.isEmpty()) data?.data?.let { uris.add(it) }
        r.success(if (resultCode == RESULT_OK && uris.isNotEmpty()) describe(uris).toString() else null)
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

    /** Folder teratas di memori HP, yang paling sering dipakai lebih dulu (tidak perlu izin). */
    private fun topDirs(): List<String> {
        val first = listOf("DCIM", "Pictures", "Download", "Documents", "Movies", "Music")
        val root = Environment.getExternalStorageDirectory()
        val all = root.listFiles()?.filter { it.isDirectory && !it.name.startsWith(".") && it.name != "Android" }?.map { it.name } ?: emptyList()
        return first.filter { it in all || File(root, it).isDirectory } + (all - first.toSet()).sortedBy { it.lowercase() }
    }

    /** Isi folder untuk pemilih kiriman di TV: folder dulu, lalu file. null = tidak bisa dibaca. */
    private fun files(path: String): JSONArray? {
        val all = File(path).listFiles() ?: return null
        val out = JSONArray()
        all.filter { !it.name.startsWith(".") }.map { it to it.isDirectory }
            .sortedWith(compareBy({ !it.second }, { it.first.name.lowercase() }))
            .forEach { (f, dir) ->
                val o = JSONObject().put("name", f.name).put("path", f.absolutePath).put("dir", dir)
                if (!dir) o.put("size", f.length()).put("ts", f.lastModified()).put("mime", Handlers.mimeOf(f.name))
                out.put(o)
            }
        return out
    }

    private fun requestOverlay(): Boolean {
        if (Popup.canOverlay(this)) return true
        for (i in listOf(
            Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")),
            Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION),
        )) {
            try { startActivity(i); return false } catch (_: Exception) {}
        }
        return false
    }

    override fun onResume() {
        super.onResume()
        Popup.uiVisible = true
        Popup.dismiss()
        Updater.resume(this)
    }

    override fun onPause() {
        Popup.uiVisible = false
        super.onPause()
    }

    /** Dari notifikasi file masuk: langsung putar. */
    private fun takePlay(intent: Intent?) {
        val id = intent?.getStringExtra("play")?.takeIf { it.isNotEmpty() } ?: return
        intent.removeExtra("play")
        Popup.open(this, id)
    }

    /** Simpan gambar aset Flutter (mis. QRIS) ke galeri: Pictures/Sandy Mind. */
    private fun saveAsset(asset: String, name: String): Boolean = try {
        val key = io.flutter.FlutterInjector.instance().flutterLoader().getLookupKeyForAsset(asset)
        val bytes = assets.open(key).use { it.readBytes() }
        if (android.os.Build.VERSION.SDK_INT >= 29) {
            val v = android.content.ContentValues().apply {
                put(android.provider.MediaStore.Images.Media.DISPLAY_NAME, name)
                put(android.provider.MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
                put(android.provider.MediaStore.Images.Media.RELATIVE_PATH, "Pictures/Sandy Mind")
            }
            val uri = contentResolver.insert(android.provider.MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v)!!
            contentResolver.openOutputStream(uri)!!.use { it.write(bytes) }
        } else {
            @Suppress("DEPRECATION")
            val dir = java.io.File(android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_PICTURES), "Sandy Mind")
            dir.mkdirs()
            val f = java.io.File(dir, name)
            f.writeBytes(bytes)
            android.media.MediaScannerConnection.scanFile(this, arrayOf(f.path), null, null)
        }
        Log.w("saved $asset to Pictures/Sandy Mind/$name")
        true
    } catch (e: Exception) {
        Log.w("save $asset failed: ${e.message}")
        false
    }
}
