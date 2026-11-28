package org.th08.port

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import kotlinx.coroutines.CompletableDeferred
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w900dp-h480dp-land")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LauncherStatsTest {
    @get:Rule
    val compose = createComposeRule()

    private val resources get() = RuntimeEnvironment.getApplication().resources
    private fun label(id: Int) = compose.onNodeWithText(resources.getString(id))
    private fun navigate(id: Int) {
        compose.onNodeWithContentDescription(resources.getString(id), useUnmergedTree = true).performClick()
    }

    @Test
    fun loadsSummarySeparatelyAndKeepsStatsThroughRefresh() {
        val initial = CompletableDeferred<Result<JSONObject>>()
        val superseded = CompletableDeferred<Result<JSONObject>>()
        val afterCommit = CompletableDeferred<Result<JSONObject>>()
        val inputs = mutableStateOf(StatsInputs())
        var fullReads = 0
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { request ->
            if (request.game == null) initial.await()
            else when (++fullReads) {
                1 -> Result.success(stats(120))
                2 -> superseded.await()
                3 -> afterCommit.await()
                4 -> Result.failure(IllegalStateException("fixture refresh failure"))
                else -> error("unexpected request $fullReads")
            }
        }
        compose.setContent {
            CompositionLocalProvider(
                LocalStrings provides resources,
                LocalStatsInputs provides inputs.value,
                LocalStatsLoader provides loader,
            ) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }

        val play = label(R.string.play)
        val bounds = play.getUnclippedBoundsInRoot()
        initial.complete(Result.success(summary()))
        label(R.string.home_best).assertIsDisplayed()
        assertEquals(bounds, play.getUnclippedBoundsInRoot())
        compose.runOnIdle { assertEquals(0, fullReads) }

        navigate(R.string.stats_title)
        val overview = label(R.string.stats_tab_overview)
        overview.assertIsDisplayed().assertIsSelected()
        label(R.string.stats_tab_history).performClick().assertIsSelected()
        navigate(R.string.nav_home)
        assertEquals(bounds, play.getUnclippedBoundsInRoot())
        navigate(R.string.stats_title)
        label(R.string.stats_tab_history).assertIsSelected()
        compose.runOnIdle { assertEquals(1, fullReads) }

        compose.runOnIdle { inputs.value = inputs.value.copy(contentRevision = 1) }
        label(R.string.stats_tab_history).assertIsSelected()
        compose.runOnIdle {
            assertEquals(2, fullReads)
            inputs.value = inputs.value.copy(saveCommit = 1)
        }
        overview.performClick()
        compose.onNodeWithText("0:00:02").assertIsDisplayed()
        afterCommit.complete(Result.success(stats(540)))
        compose.onNodeWithText("0:00:09").assertIsDisplayed()
        superseded.complete(Result.success(stats(60)))
        compose.onNodeWithText("0:00:09").assertIsDisplayed()
        compose.onNodeWithText("0:00:01").assertDoesNotExist()

        navigate(R.string.nav_home)
        compose.runOnIdle { inputs.value = inputs.value.copy(packRevision = 1) }
        compose.runOnIdle { assertEquals(3, fullReads) }
        navigate(R.string.stats_title)
        compose.onNodeWithText("0:00:09").assertIsDisplayed()
        compose.runOnIdle { assertEquals(4, fullReads) }
    }

    @Test
    @Config(qualifiers = "en-w400dp-h820dp-port")
    fun lateSummaryKeepsCompactPlayInPlace() {
        val summary = CompletableDeferred<Result<JSONObject>>()
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { request ->
            check(request.game == null)
            summary.await()
        }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        val play = label(R.string.play)
        val bounds = play.getUnclippedBoundsInRoot()
        summary.complete(Result.success(summary()))
        label(R.string.home_best).assertIsDisplayed()
        assertEquals(bounds, play.getUnclippedBoundsInRoot())
    }

    @Test
    fun blocksPlayAndWatchThroughSelectionAndCommit() {
        val work = ArrayDeque<() -> Unit>()
        val publications = ArrayDeque<() -> Unit>()
        val transfers = SaveTransfers({ work.add(it) }, { publications.add(it) })
        val replay = ReplayItem("fixture.rpy", "/fixture.rpy", score = 100)
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        var restoresSettings = false
        compose.setContent {
            CompositionLocalProvider(
                LocalStrings provides resources,
                LocalSaves provides transfers.state,
                LocalReplays provides ReplayState(items = listOf(replay)),
                LocalStatsLoader provides loader,
            ) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        val play = label(R.string.play)
        val watch = label(R.string.replays_watch)
        play.assertIsEnabled()
        compose.runOnIdle { assertTrue(transfers.beginRestore(true)) }
        play.assertIsNotEnabled()
        navigate(R.string.replays_title)
        watch.assertIsNotEnabled()
        compose.runOnIdle {
            transfers.restore { settings ->
                restoresSettings = settings
                SaveOutcome.Imported(2, null)
            }
            work.removeFirst()()
            assertTrue(restoresSettings)
            assertEquals(0, transfers.commit)
        }
        watch.assertIsNotEnabled()
        navigate(R.string.nav_home)
        play.assertIsNotEnabled()
        compose.runOnIdle { publications.removeFirst()() }
        play.assertIsEnabled()
        navigate(R.string.replays_title)
        watch.assertIsEnabled()
        assertEquals(1, transfers.commit)

        compose.runOnIdle {
            assertTrue(transfers.beginRestore(false))
            transfers.cancelRestore()
            assertFalse(transfers.state.restoring)
            assertTrue(transfers.beginRestore(false))
            transfers.restore { error("invalid ZIP") }
            work.removeFirst()()
            publications.removeFirst()()
            assertEquals(SaveOutcome.Failed(false, "invalid ZIP"), transfers.state.outcome)
            assertEquals(1, transfers.commit)
        }
        watch.assertIsEnabled()
    }

    @Test
    fun showsScoreReadErrorInsteadOfEmptyStats() {
        val detail = "fixture score.dat checksum"
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { request ->
            Result.success(if (request.game == null) summary() else stats(0, runs = 0).put("sd_error", detail))
        }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        navigate(R.string.stats_title)
        compose.onNodeWithText(resources.getString(R.string.stats_score_error, detail)).assertIsDisplayed()
        label(R.string.stats_none_title).assertDoesNotExist()
    }

    @Test
    fun wideSettingsReportsTheSelectedCategory() {
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        navigate(R.string.nav_settings)
        label(R.string.section_controls).assertIsSelected()
        label(R.string.section_sound).performClick().assertIsSelected()
    }

    private fun summary() = JSONObject("""{"runs":1,"frames":120,"best":100,"last":null}""")

    private fun stats(frames: Int, runs: Int = 1) = JSONObject("""{
      "on": true, "stage_keys": [],
      "stats": {"runs": $runs, "frames": $frames, "pairs": [], "last": [], "stages": [], "failed": []}
    }""")

    private object Actions : LauncherActions {
        override fun change(r: Setting, v: String) = Unit
        override fun reset() = Unit
        override fun recheck() = Unit
        override fun pick(r: Setting) = Unit
        override fun play() = Unit
    }
}
