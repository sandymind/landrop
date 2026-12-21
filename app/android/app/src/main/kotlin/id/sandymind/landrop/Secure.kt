package id.sandymind.landrop

import com.google.crypto.tink.subtle.X25519
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Kanal terenkripsi LanDrop (sama persis dengan rust/src/secure.rs).
 * Jabat tangan: "LDS1" + kunci publik X25519 dari tiap sisi. Kunci = HKDF-SHA256(rahasia X25519,
 * salt = SHA-256("landrop-enc:" + pairing key)), satu kunci AES-256-GCM per arah.
 * Frame: [panjang u32 BE][ciphertext + tag 16 byte], panjang dipakai sebagai AAD, nonce = penghitung.
 */
object Secure {
    val MAGIC = "LDS1".toByteArray()
    const val MAX_FRAME = 1024 * 1024
    const val TAG = 16

    fun sha256(b: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(b)

    private fun hmac(key: ByteArray, data: ByteArray): ByteArray {
        val m = Mac.getInstance("HmacSHA256")
        m.init(SecretKeySpec(key, "HmacSHA256"))
        return m.doFinal(data)
    }

    class Half(key: ByteArray) {
        private val k = SecretKeySpec(key, "AES")
        private var n = 0L
        fun cipher(mode: Int, aad: ByteArray): Cipher {
            val nonce = ByteArray(12)
            ByteBuffer.wrap(nonce, 4, 8).putLong(n)
            n++
            val c = Cipher.getInstance("AES/GCM/NoPadding")
            c.init(mode, k, GCMParameterSpec(128, nonce))
            c.updateAAD(aad)
            return c
        }
    }

    fun readExact(inp: InputStream, buf: ByteArray, off: Int = 0, len: Int = buf.size): Boolean {
        var got = 0
        while (got < len) {
            val n = inp.read(buf, off + got, len - got)
            if (n < 0) {
                if (got == 0) return false
                throw EOFException("eof")
            }
            got += n
        }
        return true
    }

    class SecureIn(private val raw: InputStream, private val half: Half) : InputStream() {
        private var buf = ByteArray(0)
        private var pos = 0
        private val lenB = ByteArray(4)

        override fun read(): Int {
            val one = ByteArray(1)
            return if (read(one, 0, 1) <= 0) -1 else one[0].toInt() and 0xff
        }

        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (len == 0) return 0
            if (pos >= buf.size) {
                if (!readExact(raw, lenB)) return -1 // ditutup normal di batas frame
                val n = ByteBuffer.wrap(lenB).int
                if (n < TAG || n > MAX_FRAME + TAG) throw IOException("frame")
                val ct = ByteArray(n)
                if (!readExact(raw, ct)) throw EOFException("eof")
                buf = try {
                    half.cipher(Cipher.DECRYPT_MODE, lenB).doFinal(ct)
                } catch (e: Exception) {
                    throw IOException("decrypt failed (different pairing key?)")
                }
                pos = 0
                if (buf.isEmpty()) return read(b, off, len)
            }
            val k = minOf(len, buf.size - pos)
            System.arraycopy(buf, pos, b, off, k)
            pos += k
            return k
        }
    }

    class SecureOut(private val raw: OutputStream, private val half: Half) : OutputStream() {
        override fun write(b: Int) = write(byteArrayOf(b.toByte()), 0, 1)

        override fun write(b: ByteArray, off: Int, len: Int) {
            var o = off
            var left = len
            while (left > 0) {
                val n = minOf(left, MAX_FRAME)
                val lenB = ByteBuffer.allocate(4).putInt(n + TAG).array()
                val ct = half.cipher(Cipher.ENCRYPT_MODE, lenB).doFinal(b, o, n)
                raw.write(lenB)
                raw.write(ct)
                o += n
                left -= n
            }
        }

        override fun flush() = raw.flush()
        override fun close() = raw.close()
    }

    /** Sisi penerima: dipanggil setelah 4 byte pertama terlihat "LDS1". */
    fun server(raw: InputStream, out: OutputStream, pairingKey: String): Pair<InputStream, OutputStream> {
        val hello = ByteArray(36)
        if (!readExact(raw, hello) || !hello.copyOfRange(0, 4).contentEquals(MAGIC)) throw IOException("not LanDrop encryption")
        val cpub = hello.copyOfRange(4, 36)
        val priv = X25519.generatePrivateKey()
        val spub = X25519.publicFromPrivate(priv)
        out.write(MAGIC + spub)
        out.flush()
        val (c2s, s2c) = keys(pairingKey, priv, cpub, spub)
        return SecureIn(raw, Half(c2s)) to SecureOut(out, Half(s2c))
    }

    private fun keys(pairingKey: String, priv: ByteArray, theirsOrC: ByteArray, spub: ByteArray, mineIsClient: Boolean = false): Pair<ByteArray, ByteArray> {
        val cpub = theirsOrC
        val shared = X25519.computeSharedSecret(priv, if (mineIsClient) spub else cpub)
        val prk = hmac(sha256("landrop-enc:$pairingKey".toByteArray()), shared)
        fun key(dir: String) = hmac(prk, "landrop v1 ".toByteArray() + dir.toByteArray() + cpub + spub + byteArrayOf(1))
        return key("c2s") to key("s2c")
    }

    /** Sisi pengirim setelah tukar kunci publik: kirim pakai c2s, terima pakai s2c. */
    fun clientStreams(raw: InputStream, out: OutputStream, pairingKey: String, priv: ByteArray, cpub: ByteArray, spub: ByteArray): Pair<InputStream, OutputStream> {
        val (c2s, s2c) = keys(pairingKey, priv, cpub, spub, mineIsClient = true)
        return SecureIn(raw, Half(s2c)) to SecureOut(out, Half(c2s))
    }
}
