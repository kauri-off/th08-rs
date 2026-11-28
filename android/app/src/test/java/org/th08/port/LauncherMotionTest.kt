package org.th08.port

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.click
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
    fun keyboardTraversalSkipsTheOutgoingPage() = duringFocusTransition {
        compose.runOnUiThread {
            assertTrue("Next must reach the incoming page", manager.moveFocus(FocusDirection.Next))
            assertEquals(1, focusedPage)
            assertFalse(manager.moveFocus(FocusDirection.Left))
            assertEquals(1, focusedPage)
            manager.clearFocus(force = true)
        }
        compose.onRoot().performKeyInput { pressKey(Key.Tab) }
        compose.runOnUiThread { assertEquals(1, focusedPage) }
        compose.onRoot().performKeyInput { pressKey(Key.DirectionLeft) }
        compose.runOnUiThread { assertEquals(1, focusedPage) }
    }

    @Test
    fun directFocusRequestRejectsTheOutgoingDescendant() = duringFocusTransition {
        compose.runOnUiThread {
            assertFalse("Outgoing child accepted a direct focus request", requesters[0].requestFocus())
            assertEquals(null, focusedPage)
            assertTrue(requesters[1].requestFocus())
            assertEquals(1, focusedPage)
            assertFalse(requesters[0].requestFocus())
            assertEquals(1, focusedPage)
        }

        move(depth, 0)
        repeat(2) { compose.mainClock.advanceTimeByFrame() }
        compose.runOnUiThread {
            assertEquals(setOf(0, 1), pages)
            assertEquals(null, focusedPage)
            assertFalse(requesters[1].requestFocus())
            assertTrue(requesters[0].requestFocus())
            assertEquals(0, focusedPage)
        }
    }

    private class FocusPages {
        val depth = mutableIntStateOf(0)
        val pages = mutableSetOf<Int>()
        val requesters = List(2) { FocusRequester() }
        lateinit var manager: FocusManager
        var focusedPage: Int? = null
    }

    private fun duringFocusTransition(test: FocusPages.() -> Unit) {
        val state = FocusPages()
        compose.setContent {
            Th08Theme {
                state.manager = LocalFocusManager.current
                LauncherPageTransition(state.depth.intValue, depth = { it }) { page ->
                    DisposableEffect(page) {
                        state.pages.add(page)
                        onDispose { state.pages.remove(page) }
                    }
                    Box(Modifier.focusGroup()) {
                        Box(
                            Modifier.size(48.dp).focusRequester(state.requesters[page])
                                .onFocusChanged {
                                    if (it.isFocused) state.focusedPage = page
                                    else if (state.focusedPage == page) state.focusedPage = null
                                }
                                .focusable(),
                        )
                    }
                }
            }
        }
        compose.runOnIdle {
            assertTrue(state.requesters[0].requestFocus())
            assertEquals(0, state.focusedPage)
        }

        compose.mainClock.autoAdvance = false
        move(state.depth, 1)
        repeat(2) { compose.mainClock.advanceTimeByFrame() }
        compose.runOnUiThread {
            assertEquals(setOf(0, 1), state.pages)
            assertEquals(null, state.focusedPage)
        }
        state.test()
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
