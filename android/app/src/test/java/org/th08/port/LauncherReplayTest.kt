package org.th08.port

import android.os.Looper
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import java.nio.file.Files
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w900dp-h480dp-land")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LauncherReplayTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun discardsInFlightListAndRefreshesInPlaceWithLatestSort() {
        val library = ReplayLibrary()
        val requests = LinkedBlockingQueue<Boolean>()
        val results = LinkedBlockingQueue<List<ReplayItem>>()
        val resources = RuntimeEnvironment.getApplication().resources
        library.source {
            requests.add(it)
            checkNotNull(results.poll(10, TimeUnit.SECONDS))
        }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalReplays provides library.state) {
                Th08Theme {
                    Column {
                        ReplaysActions(object : LauncherActions by Actions {
                            override fun replaySort(byScore: Boolean) = library.sort(byScore)
                        })
                        ReplaysScreen(emptyList(), Actions)
                    }
                }
            }
        }
        compose.runOnIdle { library.refresh() }
        assertEquals(false, requests.poll(5, TimeUnit.SECONDS))
        results.add(listOf(ReplayItem("old.rpy", "/old.rpy", score = 3701)))
        awaitPublication { library.state.items?.firstOrNull()?.file == "old.rpy" }
        compose.onNodeWithText("3,701").assertIsDisplayed()
        val watch = compose.onNodeWithText(resources.getString(R.string.replays_watch))
        watch.assertIsEnabled()

        compose.runOnIdle { library.refresh() }
        watch.assertIsNotEnabled()
        assertEquals(false, requests.poll(5, TimeUnit.SECONDS))
        compose.runOnIdle {
            library.pause(true)
            library.refresh()
        }
        compose.onNodeWithText(resources.getString(R.string.replays_sort_date)).performClick()
        compose.runOnIdle { library.pause(false) }
        results.add(listOf(ReplayItem("stale.rpy", "/stale.rpy", score = 9988)))
        awaitPublication { requests.isNotEmpty() }
        assertEquals(true, requests.poll())
        compose.onNodeWithText("3,701").assertIsDisplayed()
        compose.onNodeWithText("9,988").assertDoesNotExist()
        watch.assertIsNotEnabled()

        val damaged = parseReplayList("""{"replays":[{"file":"broken.rpy","path":"/broken.rpy","error":"bad magic"}]}""")
        results.add(listOf(ReplayItem("new.rpy", "/new.rpy", score = 9812)) + damaged)
        awaitPublication { library.state.items?.firstOrNull()?.file == "new.rpy" }
        compose.onNodeWithText("9,812").assertIsDisplayed()
        compose.onNodeWithText("3,701").assertDoesNotExist()
        compose.onNodeWithText(resources.getString(R.string.replays_damaged)).assertIsDisplayed()
        assertFalse(library.state.busy)
        watch.assertIsEnabled()
        val menus = compose.onAllNodesWithContentDescription(resources.getString(R.string.more))
        menus[menus.fetchSemanticsNodes().lastIndex].performClick()
        compose.onNodeWithText(resources.getString(R.string.last_failed_details)).performClick()
        compose.onNodeWithText("bad magic").assertIsDisplayed()
    }

    @Test
    fun runningReplayMutationKeepsReservationThroughPublication() {
        val work = ArrayDeque<() -> Unit>()
        val publications = ArrayDeque<() -> Unit>()
        val transfers = SaveTransfers({ work.add(it) }, { publications.add(it) })
        val first = Any()
        val second = Any()
        var finished = false

        assertTrue(transfers.beginReplay(first))
        assertFalse(transfers.runReplay(second, true, { error("unexpected job") }) { _, _ -> })
        assertTrue(transfers.runReplay(first, true, { "deleted" to false }) { _, _ -> finished = true })
        transfers.cancelReplay(first)
        assertFalse(transfers.beginRestore(true, second))
        work.removeFirst()()
        assertFalse(transfers.beginReplay(second))
        assertFalse(finished)
        assertEquals(0, transfers.replayCommit)

        publications.removeFirst()()
        assertTrue(finished)
        assertEquals(1, transfers.replayCommit)
        assertTrue(transfers.beginRestore(true, second))
        transfers.cancelRestore(first)
        assertFalse(transfers.beginReplay(first))
        transfers.cancelRestore(second)
        assertTrue(transfers.beginReplay(first))
    }

    @Test
    fun recreatedImportOwnsReservationUntilResultOrCancellation() {
        val originalTransfers = SaveTransfers({ it() }, { it() })
        val original = ReplayLibrary(originalTransfers)
        assertTrue(original.beginImport())
        val saved = checkNotNull(original.savePicker())
        val work = ArrayDeque<() -> Unit>()
        val transfers = SaveTransfers({ work.add(it) }, { it() })
        val recreated = ReplayLibrary(transfers)
        val other = ReplayLibrary(transfers)
        val dir = Files.createTempDirectory("replay-picker").toFile()
        try {
            recreated.restorePicker(saved, dir)
            assertFalse(other.beginImport())
            assertFalse(transfers.beginRestore(true, other))
            recreated.finishImport(true, "conflict") { "imported" to false }
            work.removeFirst()()
            assertEquals("imported", recreated.state.message)
            assertEquals(1, transfers.replayCommit)
            assertEquals(null, recreated.savePicker())

            assertTrue(other.beginImport())
            recreated.restorePicker(saved, dir)
            recreated.finishImport(true, "conflict") { error("another picker owns the reservation") }
            assertEquals("conflict", recreated.state.message)
            assertTrue(transfers.state.replayTransfer)
            other.finishImport(false, "conflict") { error("cancelled") }
            assertFalse(transfers.state.replayTransfer)
            assertTrue(transfers.beginRestore(true, recreated))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun recreatedExportWritesOnlyTheSelectedFileVersion() {
        val dir = Files.createTempDirectory("replay-picker").toFile()
        try {
            val file = dir.resolve("sample.rpy").apply { writeText("original") }
            val item = ReplayItem(file.name, file.path)
            val transfers = SaveTransfers({ it() }, { it() })
            val original = ReplayLibrary(transfers)
            original.source { listOf(item) }
            original.refresh()
            awaitPublication { original.isCurrent(item) }
            assertTrue(original.beginExport(item))
            val saved = checkNotNull(original.savePicker())
            assertFalse(ReplayLibrary(transfers).beginImport())
            original.cancelPicker()

            val work = ArrayDeque<() -> Unit>()
            val newTransfers = SaveTransfers({ work.add(it) }, { it() })
            val recreated = ReplayLibrary(newTransfers)
            recreated.restorePicker(saved, dir)
            assertFalse(newTransfers.beginRestore(true, Any()))
            recreated.finishExport("conflict") {
                assertEquals("original", it.readBytes().decodeToString())
                "exported" to false
            }
            work.removeFirst()()
            assertEquals("exported", recreated.state.message)
            assertFalse(newTransfers.state.replayTransfer)

            val mtime = Files.getLastModifiedTime(file.toPath())
            file.writeText("modified")
            Files.setLastModifiedTime(file.toPath(), mtime)
            val stale = ReplayLibrary(newTransfers)
            stale.restorePicker(saved, dir)
            var wrote = false
            stale.finishExport("conflict") { wrote = true; null to false }
            work.removeFirst()()
            assertFalse(wrote)
            assertEquals("conflict", stale.state.message)
            assertFalse(newTransfers.state.replayTransfer)
        } finally {
            dir.deleteRecursively()
        }
    }

    private fun awaitPublication(condition: () -> Boolean) {
        compose.waitUntil(5_000) {
            shadowOf(Looper.getMainLooper()).idle()
            condition()
        }
    }

    private object Actions : LauncherActions {
        override fun change(r: Setting, v: String) = Unit
        override fun reset() = Unit
        override fun recheck() = Unit
        override fun pick(r: Setting) = Unit
        override fun play() = Unit
    }
}
