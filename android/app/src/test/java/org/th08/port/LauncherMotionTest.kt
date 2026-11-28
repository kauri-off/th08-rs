package org.th08.port

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.click
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w400dp-h820dp-port")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LauncherMotionTest {
    private val scale = object : MotionDurationScale {
        override var scaleFactor = 1f
    }

    @get:Rule
    val compose = createComposeRule(effectContext = scale)

    private fun move(depth: MutableIntState, page: Int) {
        compose.runOnUiThread { depth.intValue = page }
        Snapshot.sendApplyNotifications()
    }

    @Test
    fun drillInBackAndRapidReversalKeepOutgoingControlsInert() {
        val depth = mutableIntStateOf(0)
        val composition = mutableSetOf<Int>()
        val clicks = mutableListOf<Int>()
        val requester = FocusRequester()
        var focused = false
        compose.setContent {
            Th08Theme {
                LauncherPageTransition(depth.intValue, depth = { it }) { page ->
                    DisposableEffect(page) {
                        composition.add(page)
                        onDispose { composition.remove(page) }
                    }
                    Box {
                        if (page == 0) Box(Modifier.focusRequester(requester)
                            .onFocusChanged { focused = it.isFocused }.focusable())
                        Button(onClick = { clicks.add(page) }) { Text("Page $page") }
                    }
                }
            }
        }
        val first = compose.onNodeWithText("Page 0")
        val detail = compose.onNodeWithText("Page 1")
        val restingLeft = first.getUnclippedBoundsInRoot().left
        compose.runOnIdle { assertTrue(requester.requestFocus() && focused) }

        compose.mainClock.autoAdvance = false
        move(depth, 1)
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeByFrame()
        assertEquals(setOf(0, 1), composition)
        assertTrue(detail.getUnclippedBoundsInRoot().left > restingLeft)
        first.assertDoesNotExist()
        assertEquals(false, focused)
        compose.onRoot().performTouchInput { click(Offset(16f, 22f)) }
        assertTrue(clicks.isEmpty())

        move(depth, 0)
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeByFrame()
        detail.assertDoesNotExist()
        move(depth, 1)
        compose.mainClock.advanceTimeBy(1_000)
        assertEquals(setOf(1), composition)
        assertEquals(restingLeft, detail.getUnclippedBoundsInRoot().left)
        detail.performTouchInput { click() }
        assertEquals(listOf(1), clicks)

        move(depth, 0)
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeByFrame()
        assertTrue(first.getUnclippedBoundsInRoot().left < restingLeft)
        detail.assertDoesNotExist()
        compose.mainClock.advanceTimeBy(1_000)
        assertEquals(restingLeft, first.getUnclippedBoundsInRoot().left)
        assertEquals(setOf(0), composition)
    }

    @Test
    fun zeroDurationScaleSnapsToTheDestination() {
        scale.scaleFactor = 0f
        val depth = mutableIntStateOf(0)
        val composition = mutableSetOf<Int>()
        compose.setContent {
            Th08Theme {
                LauncherPageTransition(depth.intValue, depth = { it }) { page ->
                    DisposableEffect(page) {
                        composition.add(page)
                        onDispose { composition.remove(page) }
                    }
                    Button(onClick = {}) { Text("Page $page") }
                }
            }
        }
        val restingLeft = compose.onNodeWithText("Page 0").getUnclippedBoundsInRoot().left
        compose.mainClock.autoAdvance = false
        move(depth, 1)
        repeat(4) { compose.mainClock.advanceTimeByFrame() }
        assertEquals(setOf(1), composition)
        assertEquals(restingLeft, compose.onNodeWithText("Page 1").getUnclippedBoundsInRoot().left)
    }
}
