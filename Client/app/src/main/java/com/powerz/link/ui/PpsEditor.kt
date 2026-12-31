package com.powerz.link.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.CURRENT_STEP
import com.powerz.link.data.PowerRequest
import com.powerz.link.data.TriggerPdo
import com.powerz.link.data.VOLTAGE_STEP
import com.powerz.link.data.initialRequest
import com.powerz.link.data.lowerMv
import com.powerz.link.data.parseSetpoint
import com.powerz.link.data.upperMa
import com.powerz.link.data.upperMv
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import top.yukonga.miuix.kmp.basic.Switch
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

internal fun setpoint(value: Int) = String.format(Locale.US, "%.2f", value / 1000.0)
internal fun rangeText(pdo: TriggerPdo) = "#${pdo.index}   ${setpoint(pdo.lowerMv)}–${setpoint(pdo.upperMv)} V   ${setpoint(pdo.upperMa)} A"

@Composable
internal fun PpsEditor(pdo: TriggerPdo, sent: PowerRequest?, enabled: Boolean, send: (PowerRequest) -> Unit, leading: @Composable () -> Unit, fixed: @Composable () -> Unit) {
    val initial = remember(pdo) { pdo.initialRequest(sent) } ?: return
    var draft by remember(pdo) { mutableStateOf(initial) }
    var follow by rememberSaveable { mutableStateOf(false) }
    var editing by remember(pdo) { mutableStateOf<String?>(null) }
    var pending by remember(pdo) { mutableStateOf(false) }
    val last = sent?.takeIf { it.validFor(pdo) }
    val dirty = draft != last
    val linked = follow && last != null
    val latestSend by rememberUpdatedState(send)
    fun change(target: PowerRequest, commit: Boolean) {
        if (!target.validFor(pdo) || !enabled) return
        draft = target
        pending = commit && linked && target != last
    }
    LaunchedEffect(pending, draft, enabled, linked, editing, last) {
        if (pending && enabled && linked && editing == null) {
            delay(280)
            if (pending && dirty) latestSend(draft)
        }
        pending = false
    }
    BackHandler(editing != null) { editing = null }
    val compact = LocalCompact.current
    val sliders: @Composable () -> Unit = {
        SetpointControl("电压", "V", draft.mv, pdo.lowerMv, pdo.upperMv, VOLTAGE_STEP, enabled, editing, { editing = it }) { mv, finish ->
            change(draft.copy(mv = mv), finish)
        }
        val presets = remember(pdo) { listOf(5, 9, 12, 15, 20).filter { it * 1000 in pdo.lowerMv..pdo.upperMv } }
        if (presets.isNotEmpty()) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                presets.forEach { volt ->
                    val selected = draft.mv == volt * 1000
                    Box(Modifier.height(48.dp).weight(1f).press(enabled) {
                        editing = null
                        change(draft.copy(mv = volt * 1000), true)
                    }, contentAlignment = Alignment.Center) {
                        Text("$volt V", style = Tabular, fontSize = 14.sp, color = if (selected) colorScheme.primary else Muted, fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal)
                    }
                }
            }
        }
        if (!compact) Spacer(Modifier.height(5.dp))
        SetpointControl("电流", "A", draft.ma, CURRENT_STEP, pdo.upperMa, CURRENT_STEP, enabled, editing, { editing = it }) { ma, finish ->
            change(draft.copy(ma = ma), finish)
        }
    }
    val actions: @Composable () -> Unit = {
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("自动跟调", fontSize = 14.sp, color = Muted)
            Switch(checked = follow, enabled = enabled, onCheckedChange = { pending = false; follow = it })
            Spacer(Modifier.weight(1f))
            Action(if (dirty) "应用" else "已发送", primary = true, enabled = enabled && dirty && editing == null, icon = if (dirty) Glyph.Check else null) {
                pending = false
                send(draft)
            }
        }
        if (sent != null && !sent.fixed) {
            KeyValueRow("上次发送 · #${sent.index}", "${setpoint(sent.mv)} V   /   ${setpoint(sent.ma)} A")
        }
    }
    if (LocalWide.current) {
        PageLayout(first = {
            leading()
            actions()
            fixed()
        }) { sliders() }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 22.dp)) {
            leading()
            sliders()
            actions()
            fixed()
        }
    }
}

@Composable
private fun SetpointControl(label: String, unit: String, value: Int, min: Int, max: Int, step: Int, enabled: Boolean, editing: String?, edit: (String?) -> Unit, change: (Int, Boolean) -> Unit) {
    val active = editing == label
    val formatted = remember(value) { setpoint(value) }
    val controlsEnabled = enabled && editing == null
    Row(Modifier.fillMaxWidth().heightIn(min = if (LocalCompact.current) 48.dp else 56.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, fontSize = 14.sp, color = Muted, modifier = Modifier.width(48.dp))
        if (active) {
            val focus = remember { FocusRequester() }
            var input by remember { mutableStateOf(TextFieldValue(formatted, TextRange(0, formatted.length))) }
            val parsed = parseSetpoint(input.text, min, max, step)
            fun done() {
                if (parsed != null) {
                    edit(null)
                    change(parsed, true)
                }
            }
            LaunchedEffect(Unit) { focus.requestFocus() }
            Column(Modifier.weight(1f)) {
                BasicTextField(input, {
                    if (it.text.length <= 9) input = it
                }, modifier = Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = "输入$label" }, singleLine = true,
                    textStyle = Tabular.copy(color = colorScheme.onSurface, fontSize = 26.sp, fontWeight = FontWeight.Medium),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { done() }), cursorBrush = SolidColor(colorScheme.primary))
                if (parsed == null) Text("${setpoint(min)}–${setpoint(max)} $unit · 步进 ${setpoint(step)}", color = Orange, fontSize = 11.sp)
            }
            Action("取消") { edit(null) }
            Spacer(Modifier.width(10.dp))
            Action("确定", enabled = parsed != null, onClick = ::done)
        } else {
            Row(Modifier.weight(1f).heightIn(min = 48.dp).semantics { contentDescription = "编辑$label" }.press(enabled) { edit(label) }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Reading(formatted, unit, 28)
                LineIcon(Glyph.Edit, size = 15.dp)
            }
            StepButton(label, -step, min, max, value, controlsEnabled, change)
            Spacer(Modifier.width(5.dp))
            StepButton(label, step, min, max, value, controlsEnabled, change)
        }
    }
    if (min < max) SetpointSlider(label, value, min, max, step, controlsEnabled, change)
}

@Composable
private fun StepButton(label: String, delta: Int, min: Int, max: Int, value: Int, enabled: Boolean, change: (Int, Boolean) -> Unit) {
    val increase = delta > 0
    val available = enabled && (if (increase) value < max else value > min)
    val current by rememberUpdatedState(value)
    val update by rememberUpdatedState(change)
    val allowed by rememberUpdatedState(available)
    var pressed by remember { mutableStateOf(false) }
    val description = (if (increase) "增加" else "降低") + label
    Box(Modifier.size(48.dp).semantics {
        contentDescription = description
        role = Role.Button
        if (!available) disabled()
        onClick {
            if (available) update((current + delta).coerceIn(min, max), true)
            available
        }
    }.pointerInput(min, max, delta, enabled) {
        detectTapGestures(onPress = {
            if (allowed) coroutineScope {
                val start = current
                var next = start
                pressed = true
                val repeat = launch {
                    delay(380)
                    while (next + delta in min..max) {
                        next += delta
                        update(next, false)
                        delay(75)
                    }
                }
                try {
                    val released = tryAwaitRelease()
                    repeat.cancel()
                    if (released) update(if (next == start) (next + delta).coerceIn(min, max) else next, true)
                    else if (next != start) update(start, false)
                } finally {
                    repeat.cancel()
                    pressed = false
                }
            }
        })
    }, contentAlignment = Alignment.Center) {
        val tint = when { !available -> colorScheme.disabledOnSurface; pressed -> colorScheme.primary; else -> colorScheme.onSurface }
        LineIcon(if (increase) Glyph.Plus else Glyph.Minus, color = tint, size = if (pressed) 21.dp else 24.dp)
    }
}

@Composable
private fun SetpointSlider(label: String, value: Int, min: Int, max: Int, step: Int, enabled: Boolean, change: (Int, Boolean) -> Unit) {
    val accent = if (enabled) colorScheme.primary else colorScheme.disabledOnSurface
    val rail = colorScheme.dividerLine
    val paper = colorScheme.surface
    val update by rememberUpdatedState(change)
    val current by rememberUpdatedState(value)
    var dragging by remember { mutableStateOf(false) }
    fun snap(raw: Float) = ((raw / step).roundToInt() * step).coerceIn(min, max)
    Canvas(Modifier.fillMaxWidth().height(if (LocalCompact.current) 42.dp else 48.dp).semantics {
        contentDescription = "调节$label"
        progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), min.toFloat()..max.toFloat(), (max - min) / step - 1)
        if (!enabled) disabled()
        setProgress { if (enabled) update(snap(it), true); enabled }
    }.pointerInput(min, max, step, enabled) {
        if (!enabled) return@pointerInput
        val pad = 9.dp.toPx()
        awaitEachGesture {
            val down = awaitFirstDown()
            val start = current
            val width = (size.width - pad * 2).coerceAtLeast(1f)
            fun valueAt(x: Float) = snap(min + (max - min) * ((x - pad) / width).coerceIn(0f, 1f))
            try {
                while (true) {
                    val pointer = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                    if (pointer == null || pointer.isConsumed) {
                        if (dragging) update(start, false)
                        break
                    }
                    val delta = pointer.position - down.position
                    if (!dragging && abs(delta.y) > viewConfiguration.touchSlop && abs(delta.y) > abs(delta.x)) break
                    if (abs(delta.x) > viewConfiguration.touchSlop) dragging = true
                    if (dragging || !pointer.pressed) {
                        update(valueAt(pointer.position.x), !pointer.pressed)
                        pointer.consume()
                    }
                    if (!pointer.pressed) break
                }
            } finally {
                dragging = false
            }
        }
    }) {
        val pad = 9.dp.toPx()
        val end = size.width - pad
        val thumb = Offset(pad + (end - pad) * (value - min) / (max - min), center.y)
        drawLine(rail, Offset(pad, center.y), Offset(end, center.y), 2.dp.toPx(), StrokeCap.Round)
        drawLine(accent, Offset(pad, center.y), thumb, 2.dp.toPx(), StrokeCap.Round)
        val radius = if (dragging) 8.dp.toPx() else 6.5.dp.toPx()
        drawCircle(paper, radius, thumb)
        drawCircle(accent, radius, thumb, style = Stroke(2.dp.toPx()))
    }
}
