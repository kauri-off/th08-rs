package org.th08.port

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
    fun replayExportUsesTheOriginalPathAfterActivityRecreation() {
        File(dir, "port.cfg").writeText("update_check = off\n")
        val source = File(dir, "fixture.rpy").apply { writeText("original replay bytes") }
        val target = File(dir, "exported.rpy")
        var request = 0
        ActivityScenario.launch(LauncherActivity::class.java).use { scenario ->
            compose.waitForIdle()
            scenario.onActivity { act ->
                act.replayExport(ReplayItem(source.name, source.path))
                val picker = shadowOf(act).nextStartedActivityForResult
                assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.intent.action)
                request = picker.requestCode
            }
            scenario.recreate()
            compose.waitForIdle()
            scenario.onActivity { act ->
                val result = Intent().setData(Uri.fromFile(target))
                assertTrue(act.activityResultRegistry.dispatchResult(request, Activity.RESULT_OK, result))
            }
            compose.waitUntil(5_000) { target.isFile && target.readText() == source.readText() }
        }
    }
}
