package com.powerz.link.ui

import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.MeterSample
import com.powerz.link.data.SampleWindow
import com.powerz.link.data.UiState
import com.powerz.link.data.displayCurrent
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.roundToInt
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

private val clockFormatter = DateTimeFormatter.ofPattern("HH:mm:ss")
private val probeFormatter = DateTimeFormatter.ofPattern("HH:mm:ss.SSS")
private val axisWidth = 48.dp
private val durations = listOf(10_000L, DEFAULT_SPAN, 60_000L, 300_000L, 0L)
private val labels = listOf("10 秒", "30 秒", "1 分", "5 分", "全部")

private data class RecordSummary(val start: Long, val seconds: Long, val count: Long, val available: Long?, val temp: Int?)

@Composable
fun ChartPage(live: State<UiState>, onHome: () -> Unit) {
    val session by remember(live) { derivedStateOf(structuralEqualityPolicy()) {
        val history = live.value.history
        if (history.size < 2) null else (history as? SampleWindow)?.startAt ?: history.first().at
    } }
    val startAt = session
    if (startAt == null) {
        Column {
            val online = live.value.online
            SectionHeader(if (online) "等待读数" else "暂无采样") { if (!online) Action("前往连接", onClick = onHome) }
            KeyValueRow("电压", "—  V")
            KeyValueRow("电流", "—  A")
            KeyValueRow("功率", "—  W")
        }
        return
    }
    val view = rememberViewport(startAt)
    val bounds = remember(live) { { live.value.history.takeIf { it.size >= 2 }?.timeRange() } }
    val wide = LocalWide.current && !LocalTall.current
    val compact = LocalCompact.current
    Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(26.dp)) {
        Column(Modifier.weight(if (compact) 1.62f else 1.9f).fillMaxSize()) {
            if (!compact || !wide) RangeControls(view, bounds)
            Traces(live, view, bounds, Modifier.weight(1f).fillMaxWidth())
            if (!compact) Overview(live, view)
            if (!wide) Stats(live, false)
        }
        if (wide) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 12.dp)) {
                if (compact) {
                    SectionHeader("时间范围") { Follow(view, bounds) }
                    WindowScale(view, bounds, Modifier.fillMaxWidth())
                    Overview(live, view)
                } else SectionHeader("记录")
                Stats(live, true)
            }
        }
    }
}

@Composable
private fun Stats(live: State<UiState>, wide: Boolean) {
    val tick by remember(live) { derivedStateOf(structuralEqualityPolicy()) { live.value.history.lastOrNull()?.tMs?.div(1000) } }
    val summary = remember(tick) {
        val data = Snapshot.withoutReadObservation { live.value }
        val history = data.history
        val session = history as? SampleWindow
        val first = history.firstOrNull() ?: return@remember null
        val last = history.last()
        val total = session?.count ?: history.size.toLong()
        RecordSummary(session?.startAt ?: first.at, (last.tMs - (session?.startTime ?: first.tMs)) / 1000, total, if (total > history.size) (last.tMs - first.tMs) / 1000 else null, data.temperatureC?.times(10)?.roundToInt())
    }
    val data = summary ?: return
    val temperature = data.temp?.let { "${it / 10.0} °C" } ?: "—"
    val started = remember(data.start) { clock(data.start) }
    val elapsed = remember(data.seconds) { duration(data.seconds * 1000) }
    if (wide && LocalCompact.current) {
        Row(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                RecordStat("开始", started)
                RecordStat("采样点", data.count.toString())
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                RecordStat("记录时长", elapsed)
                RecordStat("表温", temperature)
            }
        }
    } else if (wide) {
        KeyValueRow("开始时间", started)
        KeyValueRow("时长", elapsed)
        KeyValueRow("采样点", data.count.toString())
        KeyValueRow("表温", temperature)
        data.available?.let { KeyValueRow("可回看", duration(it * 1000)) }
    } else {
        Rule()
        Row(Modifier.fillMaxWidth().graphicsLayer().padding(top = 10.dp, bottom = 13.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            RecordStat("开始", started)
            RecordStat("记录时长", elapsed)
            RecordStat("采样点", data.count.toString())
            RecordStat("表温", temperature)
        }
    }
}

@Composable
private fun RecordStat(label: String, value: String) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(label, fontSize = 12.sp, color = Muted)
        Text(value, style = Tabular, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1)
    }
}

@Composable
private fun RangeControls(view: ChartViewport, bounds: () -> TimeRange?) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        WindowScale(view, bounds, Modifier.weight(1f))
        Spacer(Modifier.width(10.dp))
        Follow(view, bounds)
    }
}

@Composable
private fun Follow(view: ChartViewport, bounds: () -> TimeRange?) {
    val following by remember(view) { derivedStateOf { view.live } }
    Action(if (following) "实时" else "回到实时", enabled = !following, modifier = Modifier.width(66.dp)) {
        bounds()?.let { full -> view.selectRange(full, if (view.span == 0L || view.span >= full.length) DEFAULT_SPAN else view.span, true) }
    }
}

@Composable
private fun WindowScale(view: ChartViewport, bounds: () -> TimeRange?, modifier: Modifier) {
    val index by remember(view) { derivedStateOf { durations.indexOf(view.displayedSpan) } }
    TextTabs(labels, index, modifier, compact = true) { index ->
        bounds()?.let { view.selectRange(it, durations[index], view.live || durations[index] == 0L) }
    }
}

private class PlotCache {
    private var previous: ChartPlot? = null
    private var width = 0
    private var first = 0L

    fun get(history: List<MeterSample>, window: TimeRange, columns: Int, reverse: Boolean, key: Long, overview: Boolean = false): ChartPlot {
        val cached = previous
        if (cached != null && first == key && width == columns && (overview || cached.range == window)) return cached
        first = key
        width = columns
        return ChartPlot(history, window, columns, reverse).also { previous = it }
    }
}

private class AxisLabels {
    private var previous: AxisScale? = null
    private var texts = emptyList<Pair<Double, String>>()

    fun get(scale: AxisScale, compact: Boolean): List<Pair<Double, String>> {
        if (previous != scale) {
            val ticks = scale.ticks()
            val interval = ceil((ticks.size - 1) / (if (compact) 2.0 else 4.0)).toInt().coerceAtLeast(1)
            texts = ticks.filterIndexed { i, _ -> i % interval == 0 }.map { it to scale.label(it) }
            previous = scale
        }
        return texts
    }
}

private fun paint(pixels: Float, tint: Color, bold: Boolean = false, alignment: Paint.Align = Paint.Align.LEFT) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    textSize = pixels
    typeface = Typeface.create(if (bold) "sans-serif-medium" else "sans-serif", Typeface.NORMAL)
    color = tint.toArgb()
    textAlign = alignment
    fontFeatureSettings = "tnum,lnum"
}

@Composable
private fun Traces(live: State<UiState>, view: ChartViewport, bounds: () -> TimeRange?, modifier: Modifier) {
    val compact = LocalCompact.current
    val reverse = LocalReverseCurrent.current
    val grid = colorScheme.dividerLine
    val ink = colorScheme.onSurface
    val paper = colorScheme.surface
    val accent = colorScheme.primary
    val muted = Muted
    val density = LocalDensity.current
    val memo = remember(view, reverse) { PlotCache() }
    val update by remember(view, live) { derivedStateOf(structuralEqualityPolicy()) {
        val history = live.value.history
        if (history.size < 2) return@derivedStateOf 0L
        val range = history.timeRange().frame(view.span, view.anchor)
        val period = when { !view.live -> 1L; range.length > 600_000 -> 500L; range.length > 90_000 -> 250L; else -> 1L }
        range.end / period
    } }
    val scales = remember(compact) { List(3) { AxisLabels() } }
    val title = remember(ink, density, compact) { paint(with(density) { (if (compact) 14 else 16).sp.toPx() }, ink, true) }
    val number = remember(ink, density, compact) { paint(with(density) { (if (compact) 16 else 20).sp.toPx() }, ink, true, Paint.Align.RIGHT) }
    val unitText = remember(muted, density) { paint(with(density) { 12.sp.toPx() }, muted, alignment = Paint.Align.RIGHT) }
    val tickText = remember(muted, density, compact) { paint(with(density) { (if (compact) 9 else 10).sp.toPx() }, muted) }
    val timeText = remember(muted, density) { paint(with(density) { 11.sp.toPx() }, muted) }
    Canvas(modifier.graphicsLayer().chartGestures(view, bounds, axisWidth).semantics { contentDescription = "电压、电流、功率。点按选点，滑动回看，双指缩放" }) {
        val history = Snapshot.withoutReadObservation { live.value.history }
        if (history.size < 2) return@Canvas
        val full = history.timeRange()
        val window = full.frame(view.span, view.anchor)
        val selected = view.cursor?.let { nearestIndex(history, it) }?.let { history[it] }?.takeIf { it.tMs in window.start..window.end }
        val point = selected ?: history[(history.lowerBound(window.end + 1) - 1).coerceAtLeast(0)]
        val left = axisWidth.toPx()
        val width = (size.width - left - 3.dp.toPx()).coerceAtLeast(1f)
        val columns = (width / density.density * 1.15f).roundToInt().coerceIn(80, 1024)
        val session = history as? SampleWindow
        val plot = memo.get(history, window, columns, reverse, update)
        val canvas = drawContext.canvas.nativeCanvas
        val band = (size.height - 21.dp.toPx()) / 3
        if (band < 22.dp.toPx()) return@Canvas
        fun lane(channel: Int, label: String, unit: String, values: BucketSeries, reading: Double) {
            val scale = niceScale(values.minimum, values.maximum, unit != "A")
            val measured = reading * scale.factor
            val text = when {
                plot.size == 0 -> "—"
                unit == "W" && scale.factor == 1.0 -> fmtW(measured)
                unit != "W" && scale.factor == 1_000_000.0 -> measured.roundToInt().toString()
                else -> fmtV(measured)
            }
            val suffix = scale.unit(unit)
            val top = band * channel
            val baseline = top + minOf(number.textSize + (if (compact) 2 else 5).dp.toPx(), band * 0.36f)
            canvas.drawText(label, 0f, baseline, title)
            canvas.drawText(suffix, size.width, baseline, unitText)
            canvas.drawText(text, size.width - unitText.measureText(suffix) - 4.dp.toPx(), baseline, number)
            val plotTop = baseline + minOf(16.dp.toPx(), band * 0.16f)
            val height = (top + band - plotTop - 9.dp.toPx()).coerceAtLeast(1f)
            val gain = height / (scale.max - scale.min).coerceAtLeast(1e-12)
            fun y(v: Double) = plotTop + height - ((v - scale.min) * gain).toFloat().coerceIn(0f, height)
            for ((tick, value) in scales[channel].get(scale, compact)) {
                val tickY = y(tick)
                drawLine(grid, Offset(left, tickY), Offset(left + width, tickY), strokeWidth = 0.6.dp.toPx())
                canvas.drawText(value, 0f, tickY + tickText.textSize * 0.34f, tickText)
            }
            if (plot.size == 0) return
            drawTrace(plot, values, left, width, plotTop, height, scale.min, scale.max, if (unit == "W") accent else ink)
            if (selected != null) {
                val x = left + width * window.fraction(selected.tMs)
                drawLine(accent, Offset(x, plotTop - 4.dp.toPx()), Offset(x, plotTop + height + 4.dp.toPx()), strokeWidth = 1.dp.toPx())
                val pos = Offset(x, y(reading))
                drawCircle(paper, 3.8.dp.toPx(), pos)
                drawCircle(accent, 3.1.dp.toPx(), pos, style = Stroke(1.45.dp.toPx()))
            }
        }
        lane(0, "电压", "V", plot.voltage, point.vbusV)
        lane(1, "电流", "A", plot.current, displayCurrent(point.ibusA, reverse))
        lane(2, "功率", "W", plot.power, point.powerMagnitude)
        val origin = if (session == null) history.first().at - full.start else session.startAt - session.startTime
        val timeY = size.height - 4.dp.toPx()
        timeText.textAlign = Paint.Align.LEFT
        timeText.color = muted.toArgb()
        canvas.drawText(clock(origin + window.start), left, timeY, timeText)
        timeText.textAlign = Paint.Align.RIGHT
        canvas.drawText(clock(origin + window.end), size.width, timeY, timeText)
        timeText.textAlign = Paint.Align.CENTER
        if (selected != null) timeText.color = accent.toArgb()
        val middle = if (selected == null) duration(window.length) else Instant.ofEpochMilli(origin + selected.tMs).atZone(ZoneId.systemDefault()).format(probeFormatter)
        canvas.drawText(middle, left + width / 2, timeY, timeText)
    }
}

private fun DrawScope.drawTrace(plot: ChartPlot, values: BucketSeries, left: Float, width: Float, top: Float, height: Float, min: Double, max: Double, color: Color, miniature: Boolean = false) {
    val gain = height / (max - min).coerceAtLeast(1e-12)
    fun x(i: Int) = left + plot.x[i] * width
    fun y(v: Double) = top + height - ((v - min) * gain).toFloat().coerceIn(0f, height)
    if (plot.size == 1) {
        drawCircle(color, 2.dp.toPx(), Offset(x(0), y(values.mean[0])))
        return
    }
    val path = Path()
    if (plot.dense) {
        for (i in 0 until plot.size) {
            path.moveTo(x(i), y(values.high[i]))
            path.lineTo(x(i), y(values.low[i]))
        }
        drawPath(path, color.copy(alpha = if (miniature) 0.18f else 0.22f), style = Stroke(width = 1.dp.toPx()))
        path.reset()
    }
    for (i in 0 until plot.size) {
        val y = y(values.mean[i])
        if (i == 0) path.moveTo(x(i), y) else path.lineTo(x(i), y)
    }
    drawPath(path, color, style = Stroke((if (miniature) 1f else if (plot.dense) 1.1f else 1.35f).dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
}

@Composable
private fun Overview(live: State<UiState>, view: ChartViewport) {
    val accent = colorScheme.primary
    val line = Muted
    val grid = colorScheme.dividerLine
    val memo = remember(view) { PlotCache() }
    val bucket by remember(live) { derivedStateOf(structuralEqualityPolicy()) {
        val history = live.value.history
        if (history.size < 2) return@derivedStateOf 0L
        val full = history.timeRange()
        full.end / when { full.length >= 600_000 -> 2000L; full.length >= 120_000 -> 500L; else -> 100L }
    } }
    Canvas(Modifier.graphicsLayer().fillMaxWidth().height(52.dp).semantics { contentDescription = "功率总览，拖动回看" }.pointerInput(view) {
        awaitEachGesture {
            val down = awaitFirstDown()
            view.stop()
            val all = live.value.history.takeIf { it.size >= 2 }?.timeRange() ?: return@awaitEachGesture
            val original = all.frame(view.span, view.anchor)
            if (original.length >= all.length) return@awaitEachGesture
            fun at(x: Float) = all.timeAt(x / size.width)
            val time = at(down.position.x)
            val offset = if (time in original.start..original.end) original.end - time else original.length / 2
            view.hold(all.frame(original.length, time + offset))
            down.consume()
            do {
                val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                view.hold(all.frame(original.length, at(change.position.x) + offset))
                change.consume()
            } while (change.pressed)
        }
    }) {
        val history = Snapshot.withoutReadObservation { live.value.history }
        if (history.size < 2) return@Canvas
        val full = history.timeRange()
        val window = full.frame(view.span, view.anchor)
        val plot = memo.get(history, full, 240, false, bucket, overview = true)
        val top = 9.dp.toPx()
        val h = size.height - 2 * top
        val x0 = full.fraction(window.start) * size.width
        val x1 = full.fraction(window.end) * size.width
        val p = plot.power
        val padding = maxOf((p.maximum - p.minimum) * 0.08, 1e-8)
        drawLine(grid, Offset(0f, center.y), Offset(size.width, center.y), strokeWidth = 0.6.dp.toPx())
        drawTrace(plot, p, 0f, size.width, top, h, p.minimum - padding, p.maximum + padding, line.copy(alpha = 0.52f), true)
        drawRect(accent.copy(alpha = 0.10f), Offset(x0, top), Size(x1 - x0, h))
        for (x in listOf(x0, x1)) drawLine(accent, Offset(x, top), Offset(x, top + h), strokeWidth = 1.6.dp.toPx())
    }
}

private fun clock(timestamp: Long): String = Instant.ofEpochMilli(timestamp).atZone(ZoneId.systemDefault()).format(clockFormatter)

private fun duration(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    return if (total >= 3600) String.format(Locale.US, "%d:%02d:%02d", total / 3600, total / 60 % 60, total % 60) else String.format(Locale.US, "%02d:%02d", total / 60, total % 60)
}
