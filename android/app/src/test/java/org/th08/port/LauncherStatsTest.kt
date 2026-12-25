package org.th08.port

import android.graphics.Insets
import android.view.View
import android.view.WindowInsets
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.Density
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
                5 -> Result.success(stats(900))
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
        navigate(R.string.nav_home)
        navigate(R.string.stats_title)
        compose.onNodeWithText("0:00:15").assertIsDisplayed()
        compose.runOnIdle { assertEquals(5, fullReads) }
    }

    @Test
    @Config(qualifiers = "en-w400dp-h820dp-port")
    fun compactHeroIsCenteredAndLateSummaryKeepsPlayInPlace() {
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
        val viewport = compose.onNodeWithTag("home_viewport").getUnclippedBoundsInRoot()
        val hero = compose.onNodeWithTag("home_hero").getUnclippedBoundsInRoot()
        assertEquals((viewport.top.value + viewport.bottom.value) / 2, (hero.top.value + hero.bottom.value) / 2, 1f)
        assertEquals((viewport.left.value + viewport.right.value) / 2, (hero.left.value + hero.right.value) / 2, 1f)
        play.assertIsDisplayed()
        val bounds = play.getUnclippedBoundsInRoot()
        compose.mainClock.autoAdvance = false
        compose.runOnIdle { summary.complete(Result.success(summary())) }
        repeat(12) {
            compose.mainClock.advanceTimeByFrame()
            assertEquals(bounds, play.getUnclippedBoundsInRoot())
        }
        label(R.string.home_best).assertIsDisplayed()
        assertEquals(hero, compose.onNodeWithTag("home_hero").getUnclippedBoundsInRoot())
    }

    @Test
    @Config(qualifiers = "en-w320dp-h360dp-port")
    fun shortCompactHomeScrollsAtLargeFontScaleWithCutouts() {
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        lateinit var view: View
        var density = 0f
        compose.setContent {
            val contentView = LocalView.current
            val scale = LocalDensity.current.density
            SideEffect {
                view = contentView
                density = scale
            }
            CompositionLocalProvider(
                LocalStrings provides resources,
                LocalStatsLoader provides loader,
                LocalDensity provides Density(scale, fontScale = 2f),
            ) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        val play = label(R.string.play)
        val viewportNode = compose.onNodeWithTag("home_viewport")
        compose.runOnIdle { view.dispatchApplyWindowInsets(WindowInsets.Builder().build()) }
        val initial = viewportNode.getUnclippedBoundsInRoot()
        compose.runOnIdle {
            val cutout = WindowInsets.Type.displayCutout()
            val insets = WindowInsets.Builder()
                .setInsets(cutout, Insets.of(24, 36, 48, 54))
                .setVisible(cutout, true)
                .build()
            view.dispatchApplyWindowInsets(insets)
        }
        val viewport = viewportNode.getUnclippedBoundsInRoot()
        assertEquals(initial.left.value + 24 / density, viewport.left.value, 1f)
        assertEquals(initial.top.value + 36 / density, viewport.top.value, 1f)
        assertEquals(initial.right.value - 48 / density, viewport.right.value, 1f)
        assertEquals(initial.bottom.value - 54 / density, viewport.bottom.value, 1f)
        val hero = compose.onNodeWithTag("home_hero").getUnclippedBoundsInRoot()
        assertEquals(viewport.top.value + 16f, hero.top.value, 1f)
        assertTrue(hero.bottom > viewport.bottom)
        play.performScrollTo().assertIsDisplayed()
        val playBottom = play.getUnclippedBoundsInRoot().bottom
        val best = label(R.string.home_best)
        assertTrue(best.getUnclippedBoundsInRoot().top > playBottom)
        best.performScrollTo().assertIsDisplayed()
        compose.onNodeWithText(resources.getString(R.string.game_data), substring = true)
            .performScrollTo().assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "en-w400dp-h820dp-port")
    fun initialSettingsIncludesDeveloperAndVersionIsInformational() {
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, Actions) }
            }
        }
        label(R.string.nav_settings).performClick()
        label(R.string.developer).assertIsDisplayed().performClick()
        label(R.string.developer_summary).assertIsDisplayed()
        compose.onNodeWithContentDescription(resources.getString(R.string.back)).performClick()
        label(R.string.section_app).performClick()
        label(R.string.version).performScrollTo().assertIsDisplayed().assertHasNoClickAction()
    }

    @Test
    fun blocksPlayAndWatchThroughSelectionAndCommit() {
        val work = ArrayDeque<() -> Unit>()
        val publications = ArrayDeque<() -> Unit>()
        val transfers = SaveTransfers({ work.add(it) }, { publications.add(it) })
        val owner = Any()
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
        compose.runOnIdle { assertTrue(transfers.beginRestore(true, owner)) }
        play.assertIsNotEnabled()
        navigate(R.string.replays_title)
        watch.assertIsNotEnabled()
        compose.runOnIdle {
            transfers.restore(owner) { settings ->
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
            assertTrue(transfers.beginRestore(false, owner))
            transfers.cancelRestore(owner)
            assertFalse(transfers.state.restoring)
            assertTrue(transfers.beginRestore(false, owner))
            transfers.restore(owner) { error("invalid ZIP") }
            work.removeFirst()()
            publications.removeFirst()()
            assertEquals(SaveOutcome.Failed(false, "invalid ZIP"), transfers.state.outcome)
            assertEquals(2, transfers.commit)
            assertEquals(1, transfers.settingsCommit)
            assertTrue(transfers.beginRestore(true, owner))
            transfers.restore(owner) {
                parseSaveReply("""{"error":"Restore stopped after replacing 1 save file","backup":"/recovery.zip"}""", false)
            }
            work.removeFirst()()
            assertEquals(2, transfers.commit)
            publications.removeFirst()()
            assertEquals(3, transfers.commit)
            assertEquals(3, transfers.settingsCommit)
            assertEquals("/recovery.zip", transfers.state.recoveryBackup)
        }
        watch.assertIsEnabled()
    }

    @Test
    fun effectiveGameTextInvalidatesStatsAndScoreErrorsRetryOnRevisit() {
        val entry = Schema.load(RuntimeEnvironment.getApplication()).entries.first { it.key == "game_text" }
        val gameText = Setting(entry, "follow")
        var reads = 0
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { request ->
            Result.success(if (request.game == null) summary() else when (++reads) {
                1 -> stats(120)
                2 -> stats(0, runs = 0).put("sd_error", "transient")
                3 -> stats(180)
                else -> error("unexpected Stats read")
            })
        }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalLang provides "en", LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), listOf(gameText), GameData.Bundled, Actions) }
            }
        }
        navigate(R.string.stats_title)
        compose.onNodeWithText("0:00:02").assertIsDisplayed()
        compose.runOnIdle { gameText.value = "en" }
        compose.runOnIdle { assertEquals(1, reads) }
        compose.runOnIdle { gameText.value = "ja" }
        compose.onNodeWithText("0:00:02").assertIsDisplayed()
        compose.runOnIdle { assertEquals(2, reads) }
        navigate(R.string.nav_home)
        navigate(R.string.stats_title)
        compose.onNodeWithText("0:00:03").assertIsDisplayed()
        compose.runOnIdle { assertEquals(3, reads) }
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

    @Test
    fun disablesPersistedSettingAndResetDuringRestore() {
        val entry = Schema.load(RuntimeEnvironment.getApplication()).entries.first { it.key == "volume_master" }
        val saveState = mutableStateOf(SaveState())
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalSaves provides saveState.value, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), listOf(Setting(entry, "31")), GameData.Bundled, Actions) }
            }
        }
        navigate(R.string.nav_settings)
        label(R.string.section_sound).performClick()
        val slider = compose.onNodeWithTag("volume_master", useUnmergedTree = true)
        slider.assertIsEnabled()
        compose.onNodeWithContentDescription(resources.getString(R.string.more)).performClick()
        label(R.string.reset_all).assertIsEnabled()
        compose.runOnIdle { saveState.value = SaveState(restoring = true) }
        label(R.string.reset_all).assertIsNotEnabled()
        slider.assertIsNotEnabled()
    }

    @Test
    fun translationListRetryClearsThePreviousServerError() {
        val error = "temporary server failure"
        fun reply(server: String) = PackState.parse("""{
          "busy": null, "done": 0, "total": 0, "building": false, "line": "",
          "server": $server, "installed": [],
          "outcome": {"kind": "failed", "lang": "thpatch.net", "error": "$error"}
        }""")
        val state = mutableStateOf(PackState())
        val actions = object : LauncherActions by Actions {
            var imports = 0
            override fun packImport() { imports++ }
            var attempts = 0
            override fun packList() {
                if (++attempts == 1) state.value = reply("null")
            }
        }
        val loader: suspend (StatsRequest) -> Result<JSONObject> = { Result.success(summary()) }
        compose.setContent {
            CompositionLocalProvider(LocalStrings provides resources, LocalPacks provides state.value, LocalStatsLoader provides loader) {
                Th08Theme { LauncherScreen(emptyList(), emptyList(), GameData.Bundled, actions) }
            }
        }
        navigate(R.string.nav_settings)
        label(R.string.section_language).performClick()
        label(R.string.tr_import).performScrollTo().performClick()
        compose.runOnIdle {
            assertEquals(1, actions.imports)
            state.value = PackState(busy = "ZIP")
        }
        label(R.string.tr_import).assertIsNotEnabled()
        compose.runOnIdle { state.value = PackState() }
        label(R.string.tr_server).performScrollTo().performClick()
        compose.onNodeWithText(error).assertIsDisplayed()
        label(R.string.retry).performClick()
        compose.runOnIdle { assertEquals(2, actions.attempts) }
        label(R.string.cancel).performClick()
        compose.onNodeWithText(error, substring = true).assertIsDisplayed()
        compose.runOnIdle {
            state.value = reply("""[{"code":"en","title":"English","estimate":25,"base":[],"revision":"1"}]""")
            assertEquals(null, state.value.outcome)
            assertEquals("en", state.value.server?.single()?.code)
        }
        compose.onNodeWithText(error, substring = true).assertDoesNotExist()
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
