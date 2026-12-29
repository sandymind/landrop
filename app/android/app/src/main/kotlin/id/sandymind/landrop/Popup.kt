package id.sandymind.landrop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.File

/**
 * Kabar file/teks masuk saat TV sedang menampilkan aplikasi lain (YouTube, dsb).
 * Kartu kecil di pojok kanan atas: OK = putar, BACK = tutup, hilang sendiri.
 * Tanpa izin "tampil di atas aplikasi lain" → notifikasi biasa.
 */
object Popup {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var card: View? = null
    private var cardUsb = false
    private val hide = Runnable { dismiss() }
    @Volatile var uiVisible = false

    fun canOverlay(ctx: Context) = Settings.canDrawOverlays(ctx)

    fun isPlayable(name: String, mime: String): Boolean {
        val m = mime.ifEmpty { Handlers.mimeOf(name) }
        return m.startsWith("video/") || m.startsWith("image/") || m.startsWith("audio/")
    }

    // kiriman beruntun dari pengirim yang sama digabung dalam satu kartu
    private var burstPid = ""
    private var burstCount = 0
    private var burstAt = 0L

    /** Dipanggil dari Core.emit untuk "received" & "text". */
    fun onEvent(event: String, data: JSONObject) {
        if (!Core.isTv || uiVisible) return // LanDrop sedang di layar: Flutter yang menampilkan dialog
        val from = data.optString("from")
        val id = data.optString("id")
        val pid = data.optString("peer").ifEmpty { Core.findMsg(id)?.optString("peer").orEmpty() }
        val now = System.currentTimeMillis()
        val n = synchronized(this) {
            if (pid == burstPid && now - burstAt < 60_000) burstCount++ else { burstPid = pid; burstCount = 1 }
            burstAt = now
            burstCount
        }
        if (n >= 3) {
            // banjir: satu kartu ringkas + tombol Blokir
            show(Handlers.tr("$n new items from $from", "$n kiriman baru dari $from"),
                if (event == "received") data.optString("name") else data.optString("text"),
                Handlers.tr("Many items in a row. Block this sender?", "Banyak kiriman beruntun. Blokir pengirim ini?"),
                "", pid, from, 30_000)
            return
        }
        if (event == "received") {
            val name = data.optString("name")
            val mime = Core.findMsg(id)?.optString("mime").orEmpty()
            val play = isPlayable(name, mime)
            val dir = Core.findMsg(id)?.has("folder") == true
            show(if (dir) Handlers.tr("New folder from $from", "Folder baru dari $from") else Handlers.tr("New file from $from", "File baru dari $from"), name,
                if (play) Handlers.tr("OK = Play   ·   BACK = Close", "OK = Putar   ·   BACK = Tutup")
                else Handlers.tr("OK = Open LanDrop   ·   BACK = Close", "OK = Buka LanDrop   ·   BACK = Tutup"),
                if (play) id else "", "", from, 20_000)
        } else if (event == "text") {
            show(Handlers.tr("Message from $from", "Pesan dari $from"), data.optString("text"),
                Handlers.tr("OK = Open LanDrop   ·   BACK = Close", "OK = Buka LanDrop   ·   BACK = Tutup"), "", "", from, 20_000)
        }
    }

    /** Perangkat baru minta izin mengirim: kartu dengan Izinkan / Tolak (tetap tampil sampai dijawab, maks 2 menit). */
    @Volatile var askPid = ""

    fun ask(pid: String, from: String, what: String) {
        if (!Core.isTv || uiVisible) return // LanDrop di layar: dialog Flutter yang bertanya
        askPid = pid
        show(Handlers.tr("$from wants to send", "$from ingin mengirim"), what,
            Handlers.tr("New device. Allow it to send to this TV?", "Perangkat baru. Izinkan mengirim ke TV ini?"),
            "", "", from, 120_000, askPid = pid)
    }

    /** TV: versi baru tersedia. Saat LanDrop di layar, dialog Flutter yang menawarkan. */
    fun update(v: String) {
        if (uiVisible) { Core.emit("update_prompt", JSONObject().put("latest", v)); return }
        show(Handlers.tr("Update available", "Pembaruan tersedia"), "LanDrop $v",
            Handlers.tr("OK = Update   ·   BACK = Later", "OK = Perbarui   ·   BACK = Nanti"), UPDATE, "", "", 30_000)
    }

    /** Flashdisk bermasalah. false = belum bisa tampil sekarang (ada kartu lain), coba lagi nanti. */
    fun usb(status: String): Boolean {
        if (uiVisible) return true // LanDrop di layar: spanduk oranye sudah menjelaskan
        if (card != null) return false
        val keep = Handlers.tr("New files are kept in the TV's storage until it is back.", "File baru disimpan dulu di memori TV sampai flashdisk kembali.")
        val (title, body) = when (status) {
            "unreadable" -> Handlers.tr("Flash drive plugged in but not readable", "Flashdisk tercolok tapi tidak terbaca") to
                Handlers.tr("Close other apps that use it (such as MX Player), then unplug it and plug it in again.",
                    "Tutup aplikasi lain yang memakainya (mis. MX Player), lalu cabut dan colok lagi.")
            "other" -> Handlers.tr("This is a different flash drive", "Ini flashdisk yang berbeda") to
                Handlers.tr("To save to this one, choose its folder in LanDrop › Settings.", "Untuk menyimpan ke sini, pilih foldernya di LanDrop › Pengaturan.")
            else -> Handlers.tr("Flash drive unplugged", "Flashdisk dicabut") to keep
        }
        show(title, body, Handlers.tr("OK = Open LanDrop   ·   BACK = Close", "OK = Buka LanDrop   ·   BACK = Tutup"), "", "", "", 20_000, usb = true)
        return true
    }

    /** Flashdisk terbaca lagi: tutup kartu peringatannya. */
    fun usbDone() { main.post { if (cardUsb) dismiss() } }

    private const val UPDATE = "__update"

    fun askDone(pid: String) {
        if (askPid == pid) { askPid = ""; main.post { if (card?.tag == "ask:$pid") dismiss() } }
    }

    private fun show(title: String, body: String, hint: String, playId: String, blockPid: String, from: String, ms: Long, askPid: String = "", usb: Boolean = false) {
        val ctx = Core.app
        if (!canOverlay(ctx)) { notify(ctx, title, body, playId); return }
        main.post {
            try {
                dismiss()
                val v = build(ctx, title, body, hint, playId, blockPid, from, askPid, usb)
                if (askPid.isNotEmpty()) v.tag = "ask:$askPid"
                val wm = ctx.getSystemService(WindowManager::class.java)
                val lp = WindowManager.LayoutParams(
                    dp(ctx, 460), WindowManager.LayoutParams.WRAP_CONTENT,
                    WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                    WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                    PixelFormat.TRANSLUCENT,
                ).apply {
                    gravity = Gravity.TOP or Gravity.END
                    x = dp(ctx, 32); y = dp(ctx, 32)
                    windowAnimations = android.R.style.Animation_Toast
                }
                wm.addView(v, lp)
                card = v
                cardUsb = usb
                (v.findFocus() ?: v.findViewWithTag<View>("first") ?: v).requestFocus()
                main.postDelayed(hide, ms)
            } catch (e: Exception) {
                Log.w("popup failed: ${e.message}")
                notify(ctx, title, body, playId)
            }
        }
    }

    fun dismiss() {
        main.removeCallbacks(hide)
        val v = card ?: return
        card = null
        cardUsb = false
        try { Core.app.getSystemService(WindowManager::class.java).removeView(v) } catch (_: Exception) {}
    }

    private fun dp(ctx: Context, v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), ctx.resources.displayMetrics).toInt()

    private fun build(ctx: Context, title: String, body: String, hint: String, playId: String, blockPid: String, from: String, askPid: String = "", warn: Boolean = false): View {
        val buttons = blockPid.isNotEmpty() || askPid.isNotEmpty()
        val root = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(ctx, 18), dp(ctx, 14), dp(ctx, 20), dp(ctx, 14))
            background = GradientDrawable().apply {
                setColor(Color.parseColor("#F01B1F26"))
                cornerRadius = dp(ctx, 16).toFloat()
                setStroke(dp(ctx, 2), Color.parseColor(if (!buttons && !warn) "#3DDC97" else "#F5A623"))
            }
            elevation = dp(ctx, 8).toFloat()
        }
        root.addView(ImageView(ctx).apply {
            setImageResource(R.mipmap.ic_launcher)
        }, LinearLayout.LayoutParams(dp(ctx, 44), dp(ctx, 44)).apply { rightMargin = dp(ctx, 14) })
        val col = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }
        fun text(s: String, size: Float, color: String, bold: Boolean = false, lines: Int = 1) = TextView(ctx).apply {
            text = s
            setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
            setTextColor(Color.parseColor(color))
            if (bold) typeface = Typeface.DEFAULT_BOLD
            maxLines = lines
            ellipsize = TextUtils.TruncateAt.END
        }
        col.addView(text(title, 15f, "#9AA4B2"))
        col.addView(text(body, 19f, "#FFFFFF", bold = true, lines = 3))
        col.addView(text(hint, 13f, if (!buttons && !warn) "#3DDC97" else "#F5C26B").apply { setPadding(0, dp(ctx, 6), 0, 0) })
        root.addView(col, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))

        // tombol (kartu banjir) atau seluruh kartu sebagai satu tombol
        val keys = View.OnKeyListener { _, code, ev ->
            when (code) {
                KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_VOLUME_DOWN, KeyEvent.KEYCODE_VOLUME_MUTE -> false
                KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> false // → onClick
                KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT -> (!buttons).also { if (it && ev.action == KeyEvent.ACTION_UP) dismiss() }
                else -> {
                    // BACK atau tombol lain: tutup kartu, tombol berikutnya kembali ke aplikasi yang ditonton
                    if (ev.action == KeyEvent.ACTION_UP) dismiss()
                    true
                }
            }
        }
        if (!buttons) {
            root.isFocusable = true
            root.isFocusableInTouchMode = true
            root.tag = "first"
            root.setOnKeyListener(keys)
            root.setOnClickListener { dismiss(); act(ctx, playId) }
            return root
        }
        val wrap = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            background = root.background
            elevation = root.elevation
        }
        root.background = null
        root.elevation = 0f
        wrap.addView(root)
        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.END
            setPadding(dp(ctx, 18), 0, dp(ctx, 18), dp(ctx, 14))
        }
        fun button(label: String, color: String, onClick: () -> Unit) = TextView(ctx).apply {
            text = label
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setTextColor(Color.WHITE)
            typeface = Typeface.DEFAULT_BOLD
            setPadding(dp(ctx, 16), dp(ctx, 8), dp(ctx, 16), dp(ctx, 8))
            isFocusable = true
            isFocusableInTouchMode = true
            val bg = GradientDrawable().apply { cornerRadius = dp(ctx, 20).toFloat(); setColor(Color.parseColor("#33FFFFFF")) }
            background = bg
            setOnFocusChangeListener { _, f -> bg.setColor(Color.parseColor(if (f) color else "#33FFFFFF")) }
            setOnKeyListener(keys)
            setOnClickListener { onClick() }
        }
        val open = button(Handlers.tr("Open LanDrop", "Buka LanDrop"), "#2E7D5B") { dismiss(); act(ctx, "") }.apply { tag = "first" }
        val block = button(Handlers.tr("Block $from", "Blokir $from"), "#C0392B") {
            Guard.block(blockPid)
            synchronized(this) { burstCount = 0 }
            show(Handlers.tr("Blocked", "Diblokir"), from,
                Handlers.tr("Unblock in LanDrop › Settings", "Buka blokir di LanDrop › Pengaturan"), "", "", from, 4_000)
        }
        if (askPid.isNotEmpty()) {
            val allow = button(Handlers.tr("Allow", "Izinkan"), "#2E7D5B") { dismiss(); Guard.answer(askPid, true) }.apply { tag = "first" }
            val deny = button(Handlers.tr("Decline", "Tolak"), "#C0392B") { dismiss(); Guard.answer(askPid, false) }
            row.addView(allow)
            row.addView(deny, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(ctx, 10) })
            wrap.addView(row)
            return wrap
        }
        row.addView(open)
        row.addView(block, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(ctx, 10) })
        wrap.addView(row)
        return wrap
    }

    private fun act(ctx: Context, playId: String) {
        if (playId == UPDATE) {
            ctx.startActivity(Intent(ctx, MainActivity::class.java).putExtra("update", true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        if (playId.isNotEmpty() && open(ctx, playId) == "ok") return
        ctx.startActivity(Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** Buka file dengan pemutar bawaan (MX Player, galeri, dll). */
    fun open(ctx: Context, id: String): String {
        val m = Core.findMsg(id) ?: return "missing"
        val f = File(m.optString("path"))
        return openFile(ctx, f, m.optString("mime"))
    }

    fun openFile(ctx: Context, f: File, mime: String): String {
        if (!f.isFile) return "missing"
        val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", f)
        val i = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime.ifEmpty { Handlers.mimeOf(f.name) })
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return try { ctx.startActivity(i); "ok" } catch (e: Exception) { "noapp" }
    }

    private fun notify(ctx: Context, title: String, body: String, playId: String) {
        try {
            val nm = ctx.getSystemService(NotificationManager::class.java)
            if (Build.VERSION.SDK_INT >= 26) nm.createNotificationChannel(
                NotificationChannel("incoming", Handlers.tr("Incoming files", "File masuk"), NotificationManager.IMPORTANCE_HIGH))
            val open = Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra("play", playId)
            val pi = PendingIntent.getActivity(ctx, playId.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val b = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(ctx, "incoming") else @Suppress("DEPRECATION") Notification.Builder(ctx)
            nm.notify(2, b.setSmallIcon(R.mipmap.ic_launcher).setContentTitle(title).setContentText(body)
                .setContentIntent(pi).setAutoCancel(true).setCategory(Notification.CATEGORY_MESSAGE).build())
        } catch (e: Exception) {
            Log.w("notify failed: ${e.message}")
        }
    }
}
