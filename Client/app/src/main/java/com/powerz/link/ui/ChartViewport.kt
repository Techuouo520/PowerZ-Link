package com.powerz.link.ui

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.exponentialDecay
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

@Stable
internal class ChartViewport(private val scope: CoroutineScope, initialSpan: Long = DEFAULT_SPAN, right: Long? = null, selection: Long? = null) {
    var span by mutableLongStateOf(initialSpan)
        private set
    var anchor by mutableStateOf(right)
        private set
    var cursor by mutableStateOf(selection)
        private set
    private var requestedSpan by mutableStateOf<Long?>(null)
    val displayedSpan: Long get() = requestedSpan ?: span
    val live: Boolean get() = anchor == null
    private var motion: Job? = null

    fun stop() {
        motion?.cancel()
        motion = null
        requestedSpan = null
    }

    fun hold(window: TimeRange, probe: Long? = null) {
        span = window.length
        anchor = window.end
        cursor = probe
    }

    fun selectRange(full: TimeRange, duration: Long, follow: Boolean) {
        stop()
        val from = full.frame(span, anchor)
        val center = cursor ?: from.timeAt(0.5f)
        val target = full.frame(duration, if (follow) null else center + duration / 2)
        cursor = null
        requestedSpan = duration
        motion = scope.launch {
            if (target != from) {
                animate(0f, 1f, animationSpec = tween(205)) { amount, _ ->
                    val width = from.length + ((target.length - from.length) * amount.toDouble()).roundToLong()
                    val right = from.end + ((target.end - from.end) * amount.toDouble()).roundToLong()
                    hold(full.frame(width, right))
                }
            }
            span = duration
            anchor = if (follow) null else target.end
            requestedSpan = null
        }
    }

    fun fling(full: TimeRange, window: TimeRange, velocity: Float) {
        if (abs(velocity) < 0.18f || full.length <= window.length) return
        stop()
        motion = scope.launch {
            AnimationState(0f, velocity.coerceIn(-4f, 4f)).animateDecay(exponentialDecay(frictionMultiplier = 1.45f)) {
                val next = full.transform(window, 0f, value, 1f)
                hold(next)
                if (next.start == full.start || next.end == full.end) cancelAnimation()
            }
        }
    }
}

@Composable
internal fun rememberViewport(session: Long): ChartViewport {
    val scope = rememberCoroutineScope()
    return rememberSaveable(session, saver = listSaver(
        save = { view: ChartViewport -> listOf(session, view.span, view.anchor ?: -1L, view.cursor ?: -1L) },
        restore = { if (it[0] != session) ChartViewport(scope) else ChartViewport(scope, it[1], it[2].takeIf { n -> n >= 0 }, it[3].takeIf { n -> n >= 0 }) },
    )) { ChartViewport(scope) }
}

private enum class Gesture { Waiting, Pan, Pinch, Probe }

@Composable
internal fun Modifier.chartGestures(view: ChartViewport, range: () -> TimeRange?, inset: Dp): Modifier {
    return pointerInput(view, inset) {
        val left = inset.toPx()
        var lastTap = Offset.Zero
        var lastTime = -1000L
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val width = (size.width - left).coerceAtLeast(1f)
            fun ratio(x: Float) = ((x - left) / width).coerceIn(0f, 1f)
            view.stop()
            val full = range() ?: return@awaitEachGesture
            val initial = full.frame(view.span, view.anchor)
            var window = initial
            val probe = view.cursor
            val nearProbe = probe != null && abs(initial.fraction(probe) - ratio(down.position.x)) * width <= 26.dp.toPx()
            val velocity = VelocityTracker()
            velocity.addPosition(down.uptimeMillis, down.position)
            val slop = viewConfiguration.touchSlop
            var gesture = Gesture.Waiting
            var previous = down.position
            val started = down.uptimeMillis
            var elapsed = 0L
            while (true) {
                val event = if (gesture == Gesture.Waiting) withTimeoutOrNull((290L - elapsed).coerceAtLeast(1L)) { awaitPointerEvent() } else awaitPointerEvent()
                if (event == null) {
                    gesture = Gesture.Probe
                    view.hold(window, window.timeAt(ratio(previous.x)))
                    continue
                }
                val change = event.changes.firstOrNull { it.id == down.id } ?: event.changes.first()
                elapsed = change.uptimeMillis - started
                val pressed = event.changes.count { it.pressed }
                if (event.changes.any { it.isConsumed }) break
                if (pressed == 0) {
                    when (gesture) {
                        Gesture.Waiting -> {
                            val x = change.position.x
                            val double = change.uptimeMillis - lastTime < viewConfiguration.doubleTapTimeoutMillis && (change.position - lastTap).getDistance() < 32.dp.toPx()
                            if (double) {
                                view.hold(initial, initial.timeAt(ratio(x)))
                                view.selectRange(full, if (initial.length <= MIN_SPAN) DEFAULT_SPAN else (initial.length / 2).coerceAtLeast(MIN_SPAN), false)
                                lastTime = -1000L
                            } else {
                                view.hold(window, window.timeAt(ratio(x)))
                                lastTime = change.uptimeMillis
                                lastTap = change.position
                            }
                            change.consume()
                        }
                        Gesture.Pan -> {
                            velocity.addPosition(change.uptimeMillis, change.position)
                            view.fling(full, window, velocity.calculateVelocity().x / width)
                        }
                        else -> Unit
                    }
                    break
                }
                if (pressed >= 2) {
                    gesture = Gesture.Pinch
                    val center = event.calculateCentroid(useCurrent = false)
                    if (center.x.isFinite()) {
                        window = full.transform(window, ratio(center.x), event.calculatePan().x / width, event.calculateZoom())
                        view.hold(window)
                    }
                } else if (gesture != Gesture.Pinch) {
                    if (gesture == Gesture.Waiting) {
                        val delta = change.position - down.position
                        if (abs(delta.y) > slop && abs(delta.y) > abs(delta.x)) break
                        if (abs(delta.x) > slop) gesture = if (nearProbe || initial.length >= full.length) Gesture.Probe else Gesture.Pan
                    }
                    velocity.addPosition(change.uptimeMillis, change.position)
                    when (gesture) {
                        Gesture.Pan -> {
                            window = full.transform(initial, 0f, (change.position.x - down.position.x) / width, 1f)
                            view.hold(window)
                        }
                        Gesture.Probe -> view.hold(window, window.timeAt(ratio(change.position.x)))
                        else -> Unit
                    }
                }
                previous = change.position
                if (gesture != Gesture.Waiting) {
                    lastTime = -1000L
                    event.changes.forEach { it.consume() }
                }
            }
        }
    }
}
