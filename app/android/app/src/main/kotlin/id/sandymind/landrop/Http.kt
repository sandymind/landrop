package id.sandymind.landrop

import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread

const val CHUNK = 1024 * 1024

fun quote(s: String): String {
    val sb = StringBuilder()
    for (b in s.toByteArray()) {
        val c = b.toInt() and 0xff
        if ((c in 48..57) || (c in 65..90) || (c in 97..122)) sb.append(c.toChar())
        else sb.append('%').append("%02X".format(c))
    }
    return sb.toString()
}

fun unquote(s: String): String {
    val out = ByteArrayOutputStream()
    var i = 0
    while (i < s.length) {
        val c = s[i]
        if (c == '%' && i + 2 < s.length) {
            val h = s.substring(i + 1, i + 3).toIntOrNull(16)
            if (h != null) { out.write(h); i += 3; continue }
        }
        out.write(c.toString().toByteArray())
        i++
    }
    return out.toString("UTF-8")
}

/** HTTP/1.1 minimal (sama dengan rust/src/net.rs): satu request per koneksi, body dialirkan. */
class Req(
    val method: String,
    val path: String,
    val query: Map<String, String>,
    val headers: Map<String, String>,
    val client: InetAddress,
    val inp: InputStream,
    val out: OutputStream,
    val secure: Boolean,
) {
    var bodyLeft: Long = header("content-length").trim().toLongOrNull() ?: 0L
    var responded = false

    fun header(k: String) = headers[k.lowercase()] ?: ""
    fun contentLength() = header("content-length").trim().toLongOrNull() ?: 0L

    fun json(): JSONObject {
        if (bodyLeft <= 0 || bodyLeft > 16 * 1024 * 1024) return JSONObject()
        val b = ByteArray(bodyLeft.toInt())
        if (!Secure.readExact(inp, b)) return JSONObject()
        bodyLeft = 0
        return try { JSONObject(String(b)) } catch (e: Exception) { JSONObject() }
    }

    fun readBody(buf: ByteArray, len: Int = buf.size): Int {
        if (bodyLeft <= 0) return 0
        val n = minOf(len.toLong(), bodyLeft).toInt()
        val got = inp.read(buf, 0, n)
        if (got <= 0) throw EOFException("eof")
        bodyLeft -= got
        return got
    }

    fun head(code: Int, ctype: String, len: Long?, extra: String = "") {
        responded = true
        val sb = StringBuilder("HTTP/1.1 $code ${reason(code)}\r\nServer: LanDrop-TV/${Core.version}\r\nContent-Type: $ctype\r\n")
        if (len != null) sb.append("Content-Length: $len\r\n")
        sb.append("Connection: close\r\n").append(extra).append("\r\n")
        out.write(sb.toString().toByteArray())
    }

    fun sendBytes(code: Int, ctype: String, data: ByteArray, extra: String = "") {
        head(code, ctype, data.size.toLong(), extra)
        out.write(data)
        out.flush()
    }

    fun sendJson(o: JSONObject, code: Int = 200) =
        sendBytes(code, "application/json; charset=utf-8", o.toString().toByteArray(), "Cache-Control: no-store\r\n")

    fun fail(code: Int, text: String) = sendJson(JSONObject().put("error", text), code)

    private fun reason(code: Int) = when (code) {
        200 -> "OK"; 400 -> "Bad Request"; 401 -> "Unauthorized"; 403 -> "Forbidden"; 404 -> "Not Found"
        409 -> "Conflict"; 500 -> "Internal Server Error"; else -> "Status"
    }
}

object Http {
    private fun readLine(inp: InputStream, limit: IntArray): String? {
        val b = ByteArrayOutputStream()
        while (true) {
            val c = inp.read()
            if (c < 0) return if (b.size() == 0) null else throw EOFException("eof")
            if (--limit[0] < 0) throw IOException("header too big")
            if (c == '\n'.code) break
            b.write(c)
        }
        return b.toString("UTF-8").trimEnd('\r')
    }

    private fun parseQuery(q: String): Map<String, String> {
        val m = HashMap<String, String>()
        for (kv in q.split('&')) {
            if (kv.isEmpty()) continue
            val i = kv.indexOf('=')
            val k = unquote((if (i < 0) kv else kv.substring(0, i)).replace('+', ' '))
            val v = if (i < 0) "" else unquote(kv.substring(i + 1).replace('+', ' '))
            m[k] = v
        }
        return m
    }

    fun serve(port: Int, handler: (Req) -> Unit): ServerSocket {
        val ss = ServerSocket()
        ss.reuseAddress = true
        ss.bind(java.net.InetSocketAddress(port))
        thread(name = "http", isDaemon = true) {
            while (!ss.isClosed) {
                val s = try { ss.accept() } catch (e: IOException) { break }
                thread(isDaemon = true) { conn(s, handler) }
            }
        }
        return ss
    }

    /**
     * Ditolak di tengah kiriman (belum diizinkan, diblokir, dibatalkan): pengirim masih mengirim data.
     * Langsung menutup membuat RST dan jawaban kita hilang, jadi buang datanya sebentar (maks 3 detik)
     * sampai pengirim membaca jawabannya dan menutup sendiri.
     */
    private fun linger(s: Socket) {
        try {
            s.shutdownOutput()
            s.soTimeout = 1000
            val inp = s.getInputStream()
            val buf = ByteArray(256 * 1024)
            val end = System.nanoTime() + 3_000_000_000L
            while (System.nanoTime() < end && inp.read(buf) > 0) { /* dibuang */ }
        } catch (_: Exception) {}
    }

    private fun conn(s: Socket, handler: (Req) -> Unit) {
        try {
            s.use {
                s.soTimeout = 120_000
                s.tcpNoDelay = true
                var inp: InputStream = BufferedInputStream(s.getInputStream(), 256 * 1024)
                var out: OutputStream = s.getOutputStream()
                // intip 4 byte: "LDS1" = laptop LanDrop dengan enkripsi
                inp.mark(8)
                val peek = ByteArray(4)
                val got = Secure.readExact(inp, peek)
                inp.reset()
                var secure = false
                if (got && peek.contentEquals(Secure.MAGIC)) {
                    val (i, o) = try {
                        Secure.server(inp, out, Core.key)
                    } catch (e: Exception) {
                        Log.w("handshake from ${s.inetAddress.hostAddress} failed: ${e.message}")
                        return
                    }
                    inp = BufferedInputStream(i, 256 * 1024)
                    out = o
                    secure = true
                }
                out = BufferedOutputStream(out, 64 * 1024)
                val limit = intArrayOf(64 * 1024)
                val first = readLine(inp, limit) ?: return
                val parts = first.split(' ')
                if (parts.size < 2) return
                val headers = HashMap<String, String>()
                while (true) {
                    val line = readLine(inp, limit) ?: return
                    if (line.isEmpty()) break
                    val i = line.indexOf(':')
                    if (i > 0) headers[line.substring(0, i).trim().lowercase()] = line.substring(i + 1).trim()
                }
                val target = parts[1]
                val qi = target.indexOf('?')
                val path = if (qi < 0) target else target.substring(0, qi)
                val query = if (qi < 0) emptyMap() else parseQuery(target.substring(qi + 1))
                val req = Req(parts[0], path, query, headers, s.inetAddress, inp, out, secure)
                try {
                    handler(req)
                } catch (e: Exception) {
                    if (!req.responded) try { req.fail(500, e.message ?: "error") } catch (_: Exception) {}
                }
                try { out.flush() } catch (_: Exception) {}
                if (req.bodyLeft > 0) linger(s)
            }
        } catch (_: Exception) {
        }
    }
}
