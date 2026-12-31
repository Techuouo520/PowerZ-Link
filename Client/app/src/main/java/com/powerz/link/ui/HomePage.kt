package com.powerz.link.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.ConnState
import com.powerz.link.data.LinkMode
import com.powerz.link.data.LinkPrefs
import com.powerz.link.data.MeterSample
import com.powerz.link.data.UiState
import com.powerz.link.data.displayCurrent
import java.util.Locale
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

@Composable
fun HomePage(state: UiState, prefs: LinkPrefs, onMode: (LinkMode) -> Unit, onConnect: () -> Unit, onReconnect: () -> Unit, onChart: () -> Unit, onSettings: () -> Unit) {
    PageLayout(split = LocalWide.current && !LocalTall.current, first = {
        Measurements(state.latest, state.history, onChart)
    }) {
        DevicePanel(state, prefs, onMode, onConnect, onReconnect, onSettings)
    }
}

@Composable
private fun DevicePanel(state: UiState, prefs: LinkPrefs, onMode: (LinkMode) -> Unit, onConnect: () -> Unit, onReconnect: () -> Unit, onSettings: () -> Unit) {
    val usb = state.mode == LinkMode.USB
    val active = state.conn == ConnState.CONNECTED
    val retry = state.conn == ConnState.ERROR || state.conn == ConnState.RECONNECTING
    val host = prefs.host
    val action = when {
        active -> "断开"
        retry -> "停止重连"
        state.conn == ConnState.CONNECTING -> "取消"
        !usb && host.isBlank() -> "查找服务端"
        else -> "连接"
    }
    SectionHeader("设备") { Action(action, primary = true, icon = if (state.conn == ConnState.IDLE && !usb && host.isBlank()) Glyph.Arrow else Glyph.Power, onClick = onConnect) }
    Spacer(Modifier.height(6.dp))
    if (!active) ModeRow(state.mode, onMode)
    if (usb) {
        KeyValueRow("仪表", "KM003C")
        KeyValueRow("接口", "USB HID")
        KeyValueRow("读取频率", "${prefs.usbHz} Hz")
    } else {
        if (active) KeyValueRow("服务端", state.server?.name?.ifBlank { null } ?: "—")
        if (active) {
            KeyValueRow("地址", state.address)
        } else {
            Parameter("地址", Modifier.press(action = onSettings)) {
                Text(if (host.isBlank()) "手动输入" else "$host:${prefs.port}", style = Tabular, fontSize = 15.sp, color = colorScheme.primary, maxLines = 1)
                LineIcon(Glyph.Chevron, size = 16.dp)
            }
        }
        if (state.online) KeyValueRow("接口", modeLabel(state.server))
        KeyValueRow("采样率", if (state.online) rateLabel(state.server) else "${rateHz(prefs.rateCode)} SPS")
    }
    if (state.online) {
        KeyValueRow("表温", state.temperatureC?.let { String.format(Locale.US, "%.1f °C", it) } ?: "—")
        state.server?.firmware?.takeIf { it.isNotBlank() }?.let { KeyValueRow("固件", it) }
    } else {
        val hint = when {
            active -> "等待仪表接入"
            state.statusText != "未连接" -> state.statusText
            usb -> "用数据线连接 HID 口"
            else -> ""
        }
        Row(Modifier.fillMaxWidth().padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            if (hint.isNotBlank()) Text(hint, Modifier.weight(1f), color = if (retry) Orange else Muted, fontSize = 13.sp)
            if (retry) Action("立即重连", onClick = onReconnect)
        }
    }
}

@Composable
private fun Measurements(sample: MeterSample?, history: List<MeterSample>, onChart: () -> Unit) {
    val compact = LocalCompact.current
    val graphHeight = when { compact -> 60.dp; LocalTall.current -> (LocalHeight.current * 0.22f).coerceAtMost(300.dp); LocalWide.current -> (LocalHeight.current * 0.27f).coerceAtMost(260.dp); else -> 84.dp }
    Column(Modifier.fillMaxWidth().padding(top = if (compact) 2.dp else 14.dp, bottom = 8.dp)) {
        Text("实时功率", fontSize = 15.sp, color = Muted)
        Reading(sample?.powerMagnitude?.let(::fmtW) ?: "—", "W", when { compact -> 51; LocalTall.current -> 86; else -> 66 })
        if (history.size > 1) {
            PowerGraph(history, Modifier.fillMaxWidth().height(graphHeight).semantics { contentDescription = "查看图表" }.press(action = onChart))
        }
        Spacer(Modifier.height(if (compact) 12.dp else 22.dp))
        Row(Modifier.fillMaxWidth()) {
            Measure("电压", sample?.vbusV?.let(::fmtV) ?: "—", "V", Modifier.weight(1f), 28)
            Measure("电流", sample?.let { fmtA(displayCurrent(it.ibusA, LocalReverseCurrent.current)) } ?: "—", "A", Modifier.weight(1f), 28)
        }
        if (history.size > 1) {
            Spacer(Modifier.height(if (compact) 14.dp else 23.dp))
            PowerStats(history)
        }
    }
}

@Composable
private fun Measure(label: String, value: String, unit: String, modifier: Modifier, size: Int) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(label, fontSize = if (size > 20) 14.sp else 13.sp, color = Muted)
        Reading(value, unit, size)
    }
}

@Composable
fun Reading(value: String, unit: String, size: Int) {
    Row(horizontalArrangement = Arrangement.spacedBy(if (size > 32) 9.dp else 4.dp)) {
        Text(value, modifier = Modifier.alignByBaseline(), style = Tabular, fontSize = size.sp, fontWeight = FontWeight.Medium, letterSpacing = (-size * 0.032f).sp, maxLines = 1, softWrap = false)
        Text(unit, modifier = Modifier.alignByBaseline(), fontSize = (size * 0.43f).coerceIn(12f, 24f).sp, color = Muted, maxLines = 1)
    }
}

@Composable
private fun PowerStats(history: List<MeterSample>) {
    val stats = remember(history) {
        var min = Double.POSITIVE_INFINITY
        var max = Double.NEGATIVE_INFINITY
        var sum = 0.0
        val start = (history.size - 1800).coerceAtLeast(0)
        for (i in start..history.lastIndex) {
            val power = history[i].powerMagnitude
            min = minOf(min, power)
            max = maxOf(max, power)
            sum += power
        }
        Triple(min, sum / (history.size - start), max)
    }
    Row(Modifier.fillMaxWidth()) {
        Measure("最小功率", fmtW(stats.first), "W", Modifier.weight(1f), 18)
        Measure("平均功率", fmtW(stats.second), "W", Modifier.weight(1f), 18)
        Measure("最大功率", fmtW(stats.third), "W", Modifier.weight(1f), 18)
    }
}

@Composable
private fun PowerGraph(history: List<MeterSample>, modifier: Modifier) {
    val ink = colorScheme.onSurface
    val dot = colorScheme.primary
    val grid = colorScheme.dividerLine
    Canvas(modifier) {
        val from = (history.size - 240).coerceAtLeast(0)
        val last = history.lastIndex
        if (last <= from) return@Canvas
        val width = size.width - 4.dp.toPx()
        val height = size.height * 0.78f
        var min = history[last].powerMagnitude
        var max = min
        for (i in from..last) {
            min = minOf(min, history[i].powerMagnitude)
            max = maxOf(max, history[i].powerMagnitude)
        }
        val span = (max - min).coerceAtLeast(0.01)
        val mid = (min + max) * 0.5
        val path = Path()
        var y = center.y
        drawLine(grid, Offset(0f, y), Offset(width, y), strokeWidth = 0.75.dp.toPx())
        for (i in from..last) {
            val x = width * (i - from) / (last - from).toFloat()
            y = center.y - height * ((history[i].powerMagnitude - mid) / span).toFloat()
            if (i == from) path.moveTo(x, y) else path.lineTo(x, y)
        }
        drawPath(path, ink, style = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
        drawCircle(dot, radius = 3.dp.toPx(), center = Offset(width, y))
    }
}
