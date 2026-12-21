package id.sandymind.landrop

import android.content.Context
import android.net.wifi.WifiManager
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import kotlin.concurrent.thread

/** Temukan laptop LanDrop lewat UDP broadcast, dan umumkan TV ini (sama dengan rust/src/discovery.rs). */
object Discovery {
    private fun packet(reply: Boolean): ByteArray = JSONObject()
        .put("app", "landrop").put("v", 1).put("id", Core.id).put("name", Core.name).put("host", Core.hostLabel())
        .put("port", Core.HTTP_PORT).put("enc", 1).put("kt", Core.keyTag()).put("reply", reply)
        .put("kind", Core.kind).toString().toByteArray()

    private fun targets(): List<InetAddress> {
        val out = arrayListOf<InetAddress>(InetAddress.getByName("255.255.255.255"))
        try {
            for (ni in NetworkInterface.getNetworkInterfaces()) {
                if (!ni.isUp || ni.isLoopback) continue
                for (ia in ni.interfaceAddresses) {
                    val b = ia.broadcast ?: continue
                    if (ia.address is Inet4Address && b !in out) out.add(b)
                }
            }
        } catch (_: Exception) {}
        return out
    }

    fun start() {
        thread(name = "discovery", isDaemon = true) {
            try {
                val wm = Core.app.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
                wm.createMulticastLock("landrop").apply { setReferenceCounted(false); acquire() }
            } catch (_: Exception) {}
            var sock: DatagramSocket? = null
            while (sock == null) {
                sock = try {
                    DatagramSocket(null).apply {
                        reuseAddress = true
                        broadcast = true
                        bind(InetSocketAddress(Core.UDP_PORT))
                        soTimeout = 1000
                    }
                } catch (e: Exception) {
                    Log.w("udp bind failed: ${e.message}")
                    Thread.sleep(3000)
                    null
                }
            }
            var last = 0L
            val buf = ByteArray(4096)
            while (true) {
                try {
                    if (System.currentTimeMillis() - last > 3000) {
                        last = System.currentTimeMillis()
                        val p = packet(false)
                        for (t in targets()) try { sock.send(DatagramPacket(p, p.size, t, Core.UDP_PORT)) } catch (_: Exception) {}
                        Core.expirePeers()
                    }
                    val dp = DatagramPacket(buf, buf.size)
                    try { sock.receive(dp) } catch (_: SocketTimeoutException) { continue }
                    val d = try { JSONObject(String(dp.data, 0, dp.length)) } catch (_: Exception) { continue }
                    val id = d.optString("id")
                    if (d.optString("app") != "landrop" || id.isEmpty() || id == Core.id || d.optString("kt") != Core.keyTag() || Guard.isBlocked(id)) continue
                    val isNew = Core.peerList().none { it.id == id }
                    Core.touchPeer(id, d.optString("name", "?").take(60), d.optString("host").take(60),
                        dp.address.hostAddress ?: continue, d.optInt("port", Core.HTTP_PORT), d.optInt("enc") == 1,
                        d.optString("kind").ifEmpty { "laptop" })
                    if (isNew && !d.optBoolean("reply")) {
                        val p = packet(true)
                        sock.send(DatagramPacket(p, p.size, dp.address, Core.UDP_PORT))
                    }
                } catch (e: Exception) {
                    Thread.sleep(500)
                }
            }
        }
    }
}
