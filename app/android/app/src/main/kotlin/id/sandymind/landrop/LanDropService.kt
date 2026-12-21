package id.sandymind.landrop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/** Layanan latar depan: server LanDrop tetap jalan walau TV sedang menampilkan aplikasi lain. */
class LanDropService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nm = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= 26) {
            nm.createNotificationChannel(NotificationChannel("run", "LanDrop", NotificationManager.IMPORTANCE_MIN))
        }
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val b = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, "run") else Notification.Builder(this)
        Core.start(this)
        val text = if (Core.isTv) Handlers.tr("Ready to receive files", "Siap menerima file")
            else Handlers.tr("Sending files…", "Mengirim file…")
        val n = b.setSmallIcon(R.mipmap.ic_launcher).setContentTitle("LanDrop")
            .setContentText(text).setContentIntent(open).setOngoing(true).build()
        try {
            if (Build.VERSION.SDK_INT >= 29) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            else startForeground(1, n)
        } catch (e: Exception) {
            Log.w("startForeground failed: ${e.message}")
        }
        instance = this
        // HP: layanan hanya selama ada kiriman berjalan (hemat baterai, tanpa notifikasi permanen)
        if (!Core.isTv && Busy.n == 0) stopSelf()
        return if (Core.isTv) START_STICKY else START_NOT_STICKY
    }

    override fun onDestroy() {
        instance = null
        super.onDestroy()
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf() // Android 15+: batas waktu dataSync
    }

    companion object {
        @Volatile private var instance: LanDropService? = null

        fun maybeStop() {
            if (!Core.isTv && Busy.n == 0) instance?.stopSelf()
        }

        fun start(ctx: Context) {
            val i = Intent(ctx, LanDropService::class.java)
            try {
                if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i) else ctx.startService(i)
            } catch (e: Exception) {
                Core.start(ctx) // tanpa layanan: tetap jalan selama aplikasi terbuka
            }
        }
    }
}

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        Core.app = ctx.applicationContext
        if (!Core.isTv) return // di HP LanDrop tidak jalan sendiri setelah restart
        LanDropService.start(ctx)
    }
}

/** Hanya untuk adb (dilindungi izin DUMP): tulis status ke logcat & ubah folder simpan saat uji. */
class DebugReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        Core.start(ctx)
        intent.getStringExtra("save_dir")?.let { Core.saveDir = it; Core.saveCfg(); Core.emit("cfg", org.json.JSONObject()) }
        android.util.Log.i("LanDrop", "DEBUG " + Core.stateJson().apply { remove("history") }.put("link_all", Core.ips().map { Core.linkUrl(it) }).toString())
    }
}
