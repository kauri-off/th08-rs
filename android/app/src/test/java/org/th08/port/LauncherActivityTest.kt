package org.th08.port

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Looper
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.lifecycle.ViewModelProvider
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w400dp-h820dp-port")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LauncherActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val dir get() = RuntimeEnvironment.getApplication().filesDir

    @Test
    fun restorePickerKeepsChoiceAndGuardsBothGameLaunchesAfterRecreation() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val launch = File(dir, "launch.cfg").apply { writeText("existing") }
        var request = 0
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            scenario.onActivity { act ->
                act.saveImport(true)
                val picker = shadowOf(act).nextStartedActivityForResult
                assertEquals(Intent.ACTION_OPEN_DOCUMENT, picker.intent.action)
                request = picker.requestCode
                assertEquals(Intent.ACTION_OPEN_DOCUMENT, shadowOf(act).nextStartedActivity.action)
                act.play()
                assertNull(shadowOf(act).nextStartedActivity)
            }
            assertEquals("existing", launch.readText())

            scenario.recreate()
            compose.waitForIdle()
            scenario.onActivity { act ->
                assertEquals(true, saveTransfers.pendingSettings)
                act.replayWatch(ReplayItem("fixture.rpy", "/fixture.rpy"))
                assertNull(shadowOf(act).nextStartedActivity)
                assertEquals("existing", launch.readText())
                assertTrue(act.activityResultRegistry.dispatchResult(request, Activity.RESULT_CANCELED, null))
                assertFalse(saveTransfers.state.restoring)
                act.play()
                assertEquals(GameActivity::class.java.name, shadowOf(act).nextStartedActivity.component?.className)
            }
        }
    }

    @Test
    fun blocksPersistedWritesAndResetUntilRestorePublishes() {
        val cfg = File(dir, "port.cfg").apply { writeText("update_check = off\nvolume_master = 31\n") }
        val temp = File(dir, "port.cfg.tmp")
        val entry = Schema.load(RuntimeEnvironment.getApplication()).entries.first { it.key == "volume_master" }
        val volume = Setting(entry, "31")
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            try {
                scenario.onActivity { act ->
                    act.saveImport(true)
                    assertTrue(saveTransfers.state.restoring)
                    act.change(volume, "55")
                    act.reset()
                    assertEquals("31", volume.value)
                    assertEquals("31", PortCfg.read(cfg)["volume_master"])
                    saveTransfers.restore(ViewModelProvider(act)[ReplayLibrary::class.java]) {
                        temp.writeText("update_check = off\nvolume_master = 73\nlanguage = ja\n")
                        entered.countDown()
                        check(release.await(10, TimeUnit.SECONDS))
                        check(temp.renameTo(cfg))
                        SaveOutcome.Imported(1, null)
                    }
                }
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                scenario.onActivity { act ->
                    act.change(volume, "56")
                    act.reset()
                    assertEquals("31", volume.value)
                    assertEquals("31", PortCfg.read(cfg)["volume_master"])
                    assertEquals("73", PortCfg.read(temp)["volume_master"])
                }
            } finally {
                release.countDown()
            }
            awaitPublication { !saveTransfers.state.restoring }
            scenario.onActivity { act ->
                act.change(volume, "57")
                assertEquals("57", PortCfg.read(cfg)["volume_master"])
                assertEquals("ja", PortCfg.read(cfg)["language"])
                act.reset()
                assertNull(PortCfg.read(cfg)["volume_master"])
            }
        }
    }

    @Test
    fun replayExportUsesTheOriginalPathAfterActivityRecreation() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val source = File(dir, "fixture.rpy").apply { writeText("original replay bytes") }
        val target = File(dir, "exported.rpy")
        var request = 0
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            val library = loadReplay(scenario, source)
            val replay = checkNotNull(library.state.items).single()
            scenario.onActivity { act ->
                act.replayExport(replay)
                val picker = shadowOf(act).nextStartedActivityForResult
                assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.intent.action)
                request = picker.requestCode
                act.replayDelete(replay)
                act.saveImport(true)
                assertFalse(ViewModelProvider(act)[ReplayLibrary::class.java].mutating)
                assertFalse(saveTransfers.state.restoring)
            }
            scenario.recreate()
            compose.waitForIdle()
            scenario.onActivity { act ->
                val result = Intent().setData(Uri.fromFile(target))
                assertTrue(act.activityResultRegistry.dispatchResult(request, Activity.RESULT_OK, result))
            }
            awaitPublication { library.state.message != null }
            assertFalse(library.state.message, library.state.failed)
            assertEquals(source.readText(), target.readText())
        }
    }

    @Test
    fun pickerAndRestoreReservationsApplyAcrossLauncherInstances() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val source = File(dir, "fixture.rpy").apply { writeText("original replay bytes") }
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            val library = loadReplay(scenario, source)
            val replay = checkNotNull(library.state.items).single()
            val other = Robolectric.buildActivity(LauncherActivity::class.java).setup()
            try {
                compose.waitForIdle()
                scenario.onActivity { act ->
                    val peer = other.get()
                    act.replayExport(replay)
                    val export = shadowOf(act).nextStartedActivityForResult
                    assertEquals(Intent.ACTION_CREATE_DOCUMENT, export.intent.action)
                    peer.saveImport(true)
                    peer.replayImport()
                    assertNull(shadowOf(peer).nextStartedActivityForResult)

                    assertTrue(act.activityResultRegistry.dispatchResult(export.requestCode, Activity.RESULT_CANCELED, null))
                    peer.replayImport()
                    val import = shadowOf(peer).nextStartedActivityForResult
                    assertEquals(Intent.ACTION_OPEN_DOCUMENT, import.intent.action)
                    act.saveImport(true)
                    assertNull(shadowOf(act).nextStartedActivityForResult)

                    assertTrue(peer.activityResultRegistry.dispatchResult(import.requestCode, Activity.RESULT_CANCELED, null))
                    act.saveImport(false)
                    val restore = shadowOf(act).nextStartedActivityForResult
                    assertEquals(Intent.ACTION_OPEN_DOCUMENT, restore.intent.action)
                    peer.replayImport()
                    assertNull(shadowOf(peer).nextStartedActivityForResult)
                    assertTrue(act.activityResultRegistry.dispatchResult(restore.requestCode, Activity.RESULT_CANCELED, null))
                }
            } finally {
                other.pause().stop().destroy()
            }
        }
    }

    @Test
    fun equalMetadataRefreshInvalidatesOldCardAndLateExportResult() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val source = File(dir, "fixture.rpy").apply { writeText("original replay bytes") }
        val target = File(dir, "exported.rpy").apply { writeText("existing destination") }
        var request = 0
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            val library = loadReplay(scenario, source)
            val replay = checkNotNull(library.state.items).single()
            scenario.onActivity { act ->
                act.replayExport(replay)
                request = shadowOf(act).nextStartedActivityForResult.requestCode
                library.refresh()
            }
            awaitPublication { !library.state.busy }
            scenario.onActivity { act ->
                val refreshed = checkNotNull(library.state.items).single()
                assertEquals(replay, refreshed)
                assertTrue(library.isCurrent(refreshed))
                assertFalse(library.isCurrent(replay))
                val result = Intent().setData(Uri.fromFile(target))
                assertTrue(act.activityResultRegistry.dispatchResult(request, Activity.RESULT_OK, result))
                assertEquals(act.getString(R.string.replays_export_conflict), library.state.message)
                assertTrue(library.state.failed)
                act.replayExport(replay)
                assertNull(shadowOf(act).nextStartedActivityForResult)
            }
            assertEquals("existing destination", target.readText())
        }
    }

    @Test
    fun replacingFileWhilePickerIsOpenLeavesExistingDestinationAlone() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val source = File(dir, "fixture.rpy").apply { writeText("original replay") }
        val target = File(dir, "exported.rpy").apply { writeText("existing destination") }
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            val library = loadReplay(scenario, source)
            scenario.onActivity { act ->
                act.replayExport(checkNotNull(library.state.items).single())
                val picker = shadowOf(act).nextStartedActivityForResult
                assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.intent.action)
                val replacement = File(dir, "replacement.rpy").apply {
                    writeText("replaced replay")
                    assertEquals(source.length(), length())
                    assertTrue(setLastModified(source.lastModified()))
                }
                assertEquals(source.lastModified(), replacement.lastModified())
                assertTrue(replacement.renameTo(source))
                val result = Intent().setData(Uri.fromFile(target))
                assertTrue(act.activityResultRegistry.dispatchResult(picker.requestCode, Activity.RESULT_OK, result))
            }
            awaitPublication { library.state.message != null }
            assertTrue(library.state.failed)
            assertEquals("existing destination", target.readText())
        }
    }

    private fun loadReplay(scenario: ActivityScenario<LauncherActivity>, source: File): ReplayLibrary {
        lateinit var library: ReplayLibrary
        scenario.onActivity { act ->
            library = ViewModelProvider(act)[ReplayLibrary::class.java]
            library.source { listOf(ReplayItem(source.name, source.path)) }
            library.refresh()
        }
        awaitPublication { library.state.items?.singleOrNull()?.let(library::isCurrent) == true }
        return library
    }

    private fun awaitPublication(condition: () -> Boolean) {
        compose.waitUntil(5_000) {
            shadowOf(Looper.getMainLooper()).idle()
            condition()
        }
    }
}
