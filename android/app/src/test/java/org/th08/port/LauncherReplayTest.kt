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
