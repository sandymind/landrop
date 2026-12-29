package id.sandymind.landrop

import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.File
import java.io.IOException
import java.io.InputStream

/** Folder dari pemilih bawaan Android (ACTION_OPEN_DOCUMENT_TREE): tidak perlu izin "Akses semua file". */
object Tree {
    private val cr get() = Core.app.contentResolver
    private val COLS = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
        Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)

    private class Doc(val uri: Uri, override val name: String, override val dir: Boolean, override val size: Long, override val mtime: Long) : Node {
        override fun open(): InputStream = cr.openInputStream(uri) ?: throw IOException("cannot open")
        override fun children(): List<Node> =
            list(DocumentsContract.buildChildDocumentsUriUsingTree(uri, DocumentsContract.getDocumentId(uri)), uri)
    }

    private fun list(q: Uri, tree: Uri): List<Doc> {
        val c = cr.query(q, COLS, null, null, null) ?: throw IOException("cannot read")
        c.use {
            // penyedia cloud bisa memberi daftar yang belum lengkap
            if (c.extras?.getBoolean(DocumentsContract.EXTRA_LOADING) == true)
                throw IOException(Handlers.tr("still loading, try again", "masih dimuat, coba lagi"))
            c.extras?.getString(DocumentsContract.EXTRA_ERROR)?.let { throw IOException(it) }
            val out = ArrayList<Doc>(c.count)
            while (c.moveToNext()) {
                val dir = c.getString(2) == Document.MIME_TYPE_DIR
                out.add(Doc(DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)), c.getString(1) ?: "file", dir,
                    if (dir) 0 else if (c.isNull(3)) -1 else c.getLong(3), if (c.isNull(4)) 0 else c.getLong(4) / 1000))
            }
            return out
        }
    }

    /** Apakah [uri] sebuah folder? Tidak membaca isinya. */
    fun isFolder(uri: Uri): Boolean =
        if (uri.scheme == "file") File(uri.path ?: "").isDirectory else DocumentsContract.isTreeUri(uri)

    fun root(uri: Uri): Node {
        if (uri.scheme == "file") return FileNode(File(uri.path!!))
        val doc = DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri))
        return list(doc, uri).firstOrNull() ?: throw IOException("cannot read")
    }

    // Izin baca dari pemilih habis saat layar ditutup. Simpan selama ada folder yang dikirim, lalu lepas.
    private var users = 0
    @Synchronized fun hold(uri: Uri) {
        users++
        if (uri.scheme != "file") try { cr.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (e: Exception) {
            Log.w("folder permission: ${e.message}")
        }
    }
    @Synchronized fun release() {
        if (--users > 0) return
        for (p in cr.persistedUriPermissions) try {
            cr.releasePersistableUriPermission(p.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: Exception) {}
    }
}
