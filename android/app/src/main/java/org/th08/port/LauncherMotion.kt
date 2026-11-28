//! Motion and input routing for launcher destinations and Settings pages.
package org.th08.port

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

@Composable
internal fun <T> LauncherPageTransition(
    target: T,
    depth: (T) -> Int = { 0 },
    content: @Composable (T) -> Unit,
) {
    val motion = MaterialTheme.motionScheme
    val step = with(LocalDensity.current) { 32.dp.roundToPx() } *
        if (LocalLayoutDirection.current == LayoutDirection.Ltr) 1 else -1
    AnimatedContent(
        targetState = target,
        modifier = Modifier.fillMaxSize().clipToBounds(),
        transitionSpec = {
            val offset = step * depth(targetState).compareTo(depth(initialState))
            val enter = fadeIn(motion.slowEffectsSpec())
            val exit = fadeOut(motion.fastEffectsSpec())
            val change = if (offset == 0) enter togetherWith exit else
                (enter + slideInHorizontally(motion.defaultSpatialSpec()) { offset }) togetherWith
                    (exit + slideOutHorizontally(motion.fastSpatialSpec()) { -offset })
            change.using(null)
        },
        label = "Launcher page",
    ) { page ->
        PageInput(page == target) { content(page) }
    }
}

@Composable
private fun PageInput(active: Boolean, content: @Composable () -> Unit) {
    val focus = LocalFocusManager.current
    var hasFocus by remember { mutableStateOf(false) }
    SideEffect { if (!active && hasFocus) focus.clearFocus(force = true) }

    val unavailable = if (active) Modifier else Modifier
        .focusProperties { canFocus = false }
        .onPreviewKeyEvent { it.key != Key.Back && it.key != Key.Escape }
        .clearAndSetSemantics { hideFromAccessibility() }

    Box(
        Modifier.fillMaxSize().then(unavailable)
            .onFocusChanged { hasFocus = it.hasFocus }
            .focusGroup()
            .pointerInput(active) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (!active) event.changes.forEach { it.consume() }
                    }
                }
            },
    ) { content() }
}
