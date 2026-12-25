//! Read-only access to player files through Android's system file picker.
package org.th08.port

import android.database.MatrixCursor
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException

private const val ROOT = "data"
private val rootColumns = arrayOf(Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE,
    Root.COLUMN_FLAGS, Root.COLUMN_ICON, Root.COLUMN_MIME_TYPES)
private val fileColumns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
    Document.COLUMN_MIME_TYPE, Document.COLUMN_FLAGS, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)

class GameDocuments : DocumentsProvider() {
    private val app get() = requireNotNull(context)
    private val title get() = app.getString(R.string.app_name)

    override fun onCreate() = true

    override fun queryRoots(projection: Array<out String>?) = MatrixCursor(projection ?: rootColumns).apply {
        newRow().add(Root.COLUMN_ROOT_ID, ROOT).add(Root.COLUMN_DOCUMENT_ID, ROOT)
            .add(Root.COLUMN_TITLE, title).add(Root.COLUMN_ICON, app.applicationInfo.icon)
            .add(Root.COLUMN_FLAGS, Root.FLAG_SUPPORTS_IS_CHILD).add(Root.COLUMN_MIME_TYPES, "*/*")
    }

    private fun resolve(id: String): File? {
        val root = app.filesDir.canonicalFile
        if (id == ROOT) return root
        if (!id.startsWith("$ROOT/")) return null
        val path = id.removePrefix("$ROOT/")
        val parts = path.split('/')
        if (parts.any { it.isEmpty() || it.startsWith('.') || '\u0000' in it }) return null
        val file = File(root, path)
        if (file.canonicalFile != file) return null
        val allowed = when (parts.first()) {
            "score.dat", "port.cfg", "th08.cfg" -> parts.size == 1 && file.isFile
            "game" -> if (parts.size == 1) file.isDirectory else
                parts.size == 2 && file.name in setOf("th08.pak", "thbgm.pak") && file.isFile
            "replay" -> if (parts.size == 1) file.isDirectory else
                parts.size == 2 && file.extension.equals("rpy", true) && file.isFile
            "packs" -> if (parts.size == 1) file.isDirectory else
                File(root, "packs/${parts[1]}/pack.toml").isFile && (file.isFile || file.isDirectory)
            else -> false
        }
        return file.takeIf { allowed }
    }

    private fun document(id: String) = resolve(id) ?: throw FileNotFoundException(id)

    override fun isChildDocument(parentDocumentId: String, documentId: String) =
        documentId.startsWith("$parentDocumentId/") && resolve(parentDocumentId)?.isDirectory == true &&
            resolve(documentId) != null

    private fun MatrixCursor.include(id: String, file: File) {
        val mime = if (file.isDirectory) Document.MIME_TYPE_DIR else
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
        newRow().add(Document.COLUMN_DOCUMENT_ID, id).add(Document.COLUMN_DISPLAY_NAME, if (id == ROOT) title else file.name)
            .add(Document.COLUMN_MIME_TYPE, mime).add(Document.COLUMN_FLAGS, 0)
            .add(Document.COLUMN_SIZE, if (file.isFile) file.length() else null)
            .add(Document.COLUMN_LAST_MODIFIED, file.lastModified())
    }

    override fun queryDocument(documentId: String, projection: Array<out String>?) =
        MatrixCursor(projection ?: fileColumns).apply { include(documentId, document(documentId)) }

    override fun queryChildDocuments(parentDocumentId: String, projection: Array<out String>?, sortOrder: String?) =
        MatrixCursor(projection ?: fileColumns).apply {
            for (name in document(parentDocumentId).list().orEmpty().sorted()) {
                val id = "$parentDocumentId/$name"
                resolve(id)?.let { include(id, it) }
            }
        }

    override fun openDocument(documentId: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("Read only")
        val file = document(documentId)
        if (!file.isFile) throw FileNotFoundException(documentId)
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }
}
