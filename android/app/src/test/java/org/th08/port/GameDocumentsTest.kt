package org.th08.port

import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.io.FileNotFoundException

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class GameDocumentsTest {
    @Test
    fun onlyPlayerDocumentsAreVisibleAndReadOnly() {
        val ctx = RuntimeEnvironment.getApplication()
        val info = requireNotNull(ctx.packageManager.resolveContentProvider("${ctx.packageName}.documents", 0))
        assertEquals("android.permission.MANAGE_DOCUMENTS", info.readPermission)
        assertEquals("android.permission.MANAGE_DOCUMENTS", info.writePermission)
        val provider = GameDocuments().apply { attachInfo(ctx, info) }
        val root = provider.queryRoots(arrayOf(Root.COLUMN_DOCUMENT_ID)).use {
            assertTrue(it.moveToFirst())
            it.getString(0)
        }
        val visible = listOf("score.dat", "port.cfg", "th08.cfg", "replay/one.rpy", "game/th08.pak",
            "game/thbgm.pak", "packs/lang_en/pack.toml", "packs/lang_en/text/dialogue.json")
        val hidden = listOf("last_error.txt", "launch.cfg", ".translation-import/input.zip", "replay/other.txt",
            "game/unverified.tmp", "packs/.lang_en.new/pack.toml", "packs/.bundled", "packs/tmp/other.txt")
        for (path in visible + hidden) {
            val file = File(ctx.filesDir, path)
            file.parentFile!!.mkdirs()
            file.writeText(path)
        }
        fun children(id: String) = provider.queryChildDocuments(id, arrayOf(Document.COLUMN_DISPLAY_NAME), sortOrder = null).use {
            buildSet { while (it.moveToNext()) add(it.getString(0)) }
        }
        assertEquals(visible.map { it.substringBefore('/') }.toSet(), children(root))
        assertEquals(setOf("lang_en"), children("$root/packs"))
        assertEquals(setOf("one.rpy"), children("$root/replay"))
        for (path in visible) {
            val id = "$root/$path"
            assertTrue(provider.isChildDocument(root, id))
            val read = ParcelFileDescriptor.AutoCloseInputStream(provider.openDocument(id, "r", null))
            assertEquals(path, read.bufferedReader().use { it.readText() })
            assertThrows(FileNotFoundException::class.java) { provider.openDocument(id, "rw", null) }
        }
        assertFalse(provider.isChildDocument("$root/game", "$root/score.dat"))
        for (path in hidden + listOf("packs/lang_en/../../port.cfg", "replay/../score.dat", "/port.cfg")) {
            val id = "$root/$path"
            assertFalse(provider.isChildDocument(root, id))
            assertThrows(FileNotFoundException::class.java) { provider.queryDocument(id, null) }
            assertThrows(FileNotFoundException::class.java) { provider.openDocument(id, "r", null) }
        }
    }
}
