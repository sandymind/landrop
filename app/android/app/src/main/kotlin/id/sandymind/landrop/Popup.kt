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
    private var card: View? = null
    private val hide = Runnable { dismiss() }
    @Volatile var uiVisible = false

    fun canOverlay(ctx: Context) = Settings.canDrawOverlays(ctx)

    fun isPlayable(name: String, mime: String): Boolean {
        val m = mime.ifEmpty { Handlers.mimeOf(name) }
        return m.startsWith("video/") || m.startsWith("image/") || m.startsWith("audio/")
    }

    /** Dipanggil dari Core.emit untuk "received" & "text". */
    fun onEvent(event: String, data: JSONObject) {
        if (!Core.isTv || uiVisible) return // LanDrop sedang di layar: Flutter yang menampilkan dialog
        val from = data.optString("from")
        if (event == "received") {
            val id = data.optString("id")
            val name = data.optString("name")
            val mime = Core.findMsg(id)?.optString("mime").orEmpty()
            val play = isPlayable(name, mime)
            show(Handlers.tr("New file from $from", "File baru dari $from"), name,
                if (play) Handlers.tr("OK = Play   ·   BACK = Close", "OK = Putar   ·   BACK = Tutup")
                else Handlers.tr("OK = Open LanDrop   ·   BACK = Close", "OK = Buka LanDrop   ·   BACK = Tutup"),
                if (play) id else "", 20_000)
        } else if (event == "text") {
            show(Handlers.tr("Message from $from", "Pesan dari $from"), data.optString("text"),
                Handlers.tr("OK = Open LanDrop   ·   BACK = Close", "OK = Buka LanDrop   ·   BACK = Tutup"), "", 20_000)
        }
    }

    private fun show(title: String, body: String, hint: String, playId: String, ms: Long) {
        val ctx = Core.app
        if (!canOverlay(ctx)) { notify(ctx, title, body, playId); return }
        main.post {
            try {
                dismiss()
                val v = build(ctx, title, body, hint, playId)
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
                v.requestFocus()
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
        try { Core.app.getSystemService(WindowManager::class.java).removeView(v) } catch (_: Exception) {}
    }

    private fun dp(ctx: Context, v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), ctx.resources.displayMetrics).toInt()

    private fun build(ctx: Context, title: String, body: String, hint: String, playId: String): View {
        val root = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(ctx, 18), dp(ctx, 14), dp(ctx, 20), dp(ctx, 14))
            background = GradientDrawable().apply {
                setColor(Color.parseColor("#F01B1F26"))
                cornerRadius = dp(ctx, 16).toFloat()
                setStroke(dp(ctx, 2), Color.parseColor("#3DDC97"))
            }
            elevation = dp(ctx, 8).toFloat()
            isFocusable = true
            isFocusableInTouchMode = true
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
        col.addView(text(hint, 13f, "#3DDC97").apply { setPadding(0, dp(ctx, 6), 0, 0) })
        root.addView(col, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        root.setOnKeyListener { _, code, ev ->
            when (code) {
                KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_VOLUME_DOWN, KeyEvent.KEYCODE_VOLUME_MUTE -> false
                KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                    if (ev.action == KeyEvent.ACTION_UP) { dismiss(); act(ctx, playId) }
                    true
                }
                else -> {
                    // BACK atau tombol lain: tutup kartu, tombol berikutnya kembali ke aplikasi yang ditonton
                    if (ev.action == KeyEvent.ACTION_UP) dismiss()
                    true
                }
            }
        }
        root.setOnClickListener { dismiss(); act(ctx, playId) }
        return root
    }

    private fun act(ctx: Context, playId: String) {
        if (playId.isNotEmpty() && open(ctx, playId) == "ok") return
        ctx.startActivity(Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** Buka file dengan pemutar bawaan (MX Player, galeri, dll). */
    fun open(ctx: Context, id: String): String {
        val m = Core.findMsg(id) ?: return "missing"
        val f = File(m.optString("path"))
        if (!f.isFile) return "missing"
        val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", f)
        val i = Intent(Intent.ACTION_VIEW).setDataAndType(uri, m.optString("mime", Handlers.mimeOf(f.name)))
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
