package com.powerz.link.ui

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.EmarkerInfo
import com.powerz.link.data.PowerRequest
import com.powerz.link.data.Proto
import com.powerz.link.data.TriggerPdo
import com.powerz.link.data.UiState
import com.powerz.link.data.displayCurrent
import com.powerz.link.data.supportsPps
import java.util.Locale
import kotlin.math.abs
import kotlinx.coroutines.delay
import top.yukonga.miuix.kmp.basic.Text

internal class PdTools {
    var kind by mutableIntStateOf(0)
    var emulation by mutableIntStateOf(0)
    var sink by mutableIntStateOf(0)
    var reading by mutableStateOf(false)
    var temporary by mutableStateOf(false)
    var readAt by mutableLongStateOf(0L)
    var failed by mutableStateOf(false)
    var busy by mutableStateOf(false)
    var closing by mutableStateOf(false)

    fun enter(): ByteArray = Proto.triggerEnter(kind, emulation, sink)
}

@Composable
internal fun rememberPdTools(state: UiState, emarker: EmarkerInfo?, onTrigger: (ByteArray) -> Unit): PdTools {
    val tools = remember(state.mode) { PdTools() }
    val send by rememberUpdatedState(onTrigger)
    val available by rememberUpdatedState(state.canTrigger)
    fun finishReading(failed: Boolean) {
        tools.reading = false
        tools.failed = failed
        if (tools.temporary && available) send(Proto.triggerClose())
        tools.temporary = false
    }
    LaunchedEffect(tools.reading, state.canTrigger, emarker?.at) {
        if (tools.reading && (!available || (emarker != null && emarker.at > tools.readAt))) finishReading(!available)
    }
    LaunchedEffect(tools.reading) {
        if (tools.reading) {
            delay(7000)
            finishReading(true)
        }
    }
    LaunchedEffect(tools.busy, state.triggerState) {
        if (tools.busy) {
            if (state.triggerState == 0 || state.triggerState == 3) delay(1400) else delay(300)
            tools.busy = false
        }
    }
    LaunchedEffect(tools.closing, state.triggerState) {
        if (tools.closing && state.triggerState != 0 && state.triggerState != 3) delay(3000)
        tools.closing = false
    }
    DisposableEffect(tools) {
        onDispose { if (tools.temporary && available) send(Proto.triggerClose()) }
    }
    return tools
}

@Composable
internal fun OutputPage(state: UiState, tools: PdTools, visible: Boolean, onHome: () -> Unit, onTrigger: (ByteArray) -> Unit) {
    val active = state.canTrigger && state.triggerState in 1..4 && state.triggerState != 3 && !tools.temporary
    val opening = state.triggerState == 1
    val adjustable = remember(state.triggerPdos) { state.triggerPdos.filter { it.supportsPps } }
    val fixed = remember(state.triggerPdos) { state.triggerPdos.filter { it.kind == 0 && it.maxMa > 0 && it.maxMv > 0 } }
    val enabled = active && visible && !opening && !tools.busy && !tools.reading && !tools.closing
    var selected by rememberSaveable { mutableIntStateOf(0) }
    val pps = adjustable.firstOrNull { it.index == selected } ?: adjustable.firstOrNull { it.index == state.lastRequest?.index } ?: adjustable.firstOrNull()
    fun submit(bytes: ByteArray) {
        if (!tools.busy) {
            tools.busy = true
            onTrigger(bytes)
        }
    }
    val left: @Composable () -> Unit = {
        OutputReadings(state)
        Rule(Modifier.padding(bottom = 8.dp))
        SectionHeader(if (active && pps != null) "PPS 调压" else "PD 诱骗") {
            when {
                !state.online -> Action("前往连接", onClick = onHome)
                !state.canTrigger -> Text("未找到 CDC 接口", fontSize = 13.sp, color = Orange)
                tools.temporary -> Text("读取线缆中", fontSize = 13.sp, color = Muted)
                active -> {
                    Action("刷新", enabled = enabled, icon = Glyph.Refresh) { submit(Proto.triggerReadPdo()) }
                    Spacer(Modifier.size(18.dp))
                    Action(if (tools.closing) "退出中" else "退出", enabled = visible && !tools.reading && !tools.closing, icon = Glyph.Power) {
                        tools.closing = true
                        onTrigger(Proto.triggerClose())
                    }
                }
                else -> Action(if (tools.busy) "启动中" else "启动", enabled = !tools.busy, primary = true, icon = Glyph.Power) { submit(tools.enter()) }
            }
        }
        if (state.triggerState == 3) Text(state.triggerText, fontSize = 13.sp, color = Red)
        if (state.triggerState == 2 && state.triggerText == "请求失败") Text(state.triggerText, fontSize = 13.sp, color = Red)
        if (active && (opening || state.triggerPdos.isEmpty())) {
            Text(if (opening) "正在协商…" else "读取档位中…", fontSize = 14.sp, color = Muted, modifier = Modifier.padding(vertical = 12.dp))
        }
    }
    if (active && !opening && pps != null) {
        PpsEditor(pps, state.lastRequest, enabled, send = { onTrigger(it.payload()) }, leading = {
            left()
            Choice("档位", adjustable.map(::rangeText), adjustable.indexOf(pps), enabled && adjustable.size > 1) { selected = adjustable[it].index }
        }, fixed = {
            if (fixed.isNotEmpty()) {
                Rule(Modifier.padding(vertical = 8.dp))
                FixedChoices(fixed, state.lastRequest, false, enabled, onTrigger)
            }
        })
        return
    }
    val controls: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().animateContentSize(tween(220))) {
            if (!active) {
                Choice("协议", listOf("自动", "PD 3.0", "PD 3.1", "私有 PPS"), tools.kind, !tools.reading) { tools.kind = it }
                Choice("E-Marker 模拟", listOf("关闭", "20 V 5 A", "50 V 5 A"), tools.emulation, !tools.reading) { tools.emulation = it }
                Choice("受端能力", listOf("3 A PPS", "5 A PPS"), tools.sink, !tools.reading) { tools.sink = it }
            } else if (!opening) {
                if (fixed.isNotEmpty()) FixedChoices(fixed, state.lastRequest, true, enabled, onTrigger)
                if (state.triggerPdos.isNotEmpty() && fixed.isEmpty()) Text("没有可用档位", fontSize = 14.sp, color = Muted)
            }
        }
    }
    if (LocalWide.current) {
        PageLayout(first = { left() }) { controls() }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 22.dp)) {
            left()
            controls()
        }
    }
}

@Composable
private fun OutputReadings(state: UiState) {
    val status = state.pdStatus
    Row(Modifier.fillMaxWidth().padding(vertical = if (LocalCompact.current) 9.dp else 17.dp)) {
        val labels = listOf("VBUS", "IBUS", "实测功率")
        val values = listOf(status?.let { fmtV(it.vbusV) }, status?.let { fmtA(displayCurrent(it.ibusA, LocalReverseCurrent.current)) }, status?.let { fmtW(abs(it.vbusV * it.ibusA)) })
        val units = listOf("V", "A", "W")
        labels.forEachIndexed { index, label ->
            Column(Modifier.weight(1f)) {
                Text(label, fontSize = 13.sp, color = Muted, modifier = Modifier.height(24.dp))
                Reading(values[index] ?: "—", units[index], 18)
            }
        }
    }
}

@Composable
private fun FixedChoices(fixed: List<TriggerPdo>, sent: PowerRequest?, onlyFixed: Boolean, enabled: Boolean, onTrigger: (ByteArray) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    if (onlyFixed) SectionHeader("固定档") else Parameter("固定档", Modifier.press { expanded = !expanded }) {
        Text("${fixed.size} 档", fontSize = 14.sp, color = Muted)
        Chevron(expanded)
    }
    Reveal(onlyFixed || expanded) {
        Column(Modifier.fillMaxWidth()) {
            fixed.forEach { pdo ->
                val target = PowerRequest(pdo.index, 0, 0)
                Row(Modifier.fillMaxWidth().heightIn(min = 50.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("#${pdo.index}", style = Tabular, color = Muted, fontSize = 13.sp)
                    Text("${setpoint(pdo.maxMv)} V   /   ${setpoint(pdo.maxMa)} A", fontSize = 15.sp, style = Tabular, modifier = Modifier.weight(1f))
                    Action(if (sent == target) "已发送" else "请求", enabled = enabled && sent != target) { onTrigger(target.payload()) }
                }
            }
        }
    }
}

@Composable
internal fun CablePage(state: UiState, emarker: EmarkerInfo?, tools: PdTools, onTrigger: (ByteArray) -> Unit) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        SectionHeader("E-Marker") {
            if (state.canTrigger) Action(if (tools.reading) "读取中" else "读取", enabled = !tools.reading && state.triggerState != 1 && !tools.busy, icon = Glyph.Refresh) {
                tools.readAt = System.currentTimeMillis()
                tools.failed = false
                tools.reading = true
                tools.temporary = state.triggerState != 2 && state.triggerState != 4
                onTrigger(if (tools.temporary) tools.enter() else Proto.triggerRaw("pd data=018F1001A000FF"))
            }
        }
        if (!tools.reading && (tools.failed || emarker == null)) {
            Text(when { tools.failed -> "未读到 E-Marker"; !state.online -> "等待仪表"; else -> "暂无线缆信息" }, fontSize = 14.sp, color = if (tools.failed) Orange else Muted)
        }
        if (emarker != null) {
            KeyValueRow("电流", String.format(Locale.US, "%.1f A", emarker.currentAmps))
            KeyValueRow("最高电压", "${emarker.maxVoltageVolts} V")
            KeyValueRow("最大功率", "${emarker.maxWatts} W")
            KeyValueRow("速率", emarker.speed)
            Rule(Modifier.padding(vertical = 12.dp))
            KeyValueRow("类型", emarker.productType)
            KeyValueRow("VBUS 直通", if (emarker.vbusThrough) "是" else "否")
            var detail by rememberSaveable { mutableStateOf(false) }
            Parameter("身份信息", Modifier.press { detail = !detail }) { Chevron(detail) }
            Reveal(detail) {
                Column(Modifier.fillMaxWidth()) {
                    KeyValueRow("厂商 ID", "0x%04X".format(Locale.US, emarker.vendorId))
                    KeyValueRow("产品 ID", "0x%04X".format(Locale.US, emarker.productId))
                    KeyValueRow("版本", "0x%04X".format(Locale.US, emarker.bcdDevice))
                    KeyValueRow("认证 XID", "0x%08X".format(Locale.US, emarker.certificationXid))
                    Text(emarker.rawHex, fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = Muted)
                }
            }
        }
    }
}

@Composable
internal fun TerminalPage(state: UiState, onTrigger: (ByteArray) -> Unit, openControls: () -> Unit) {
    val active = state.canTrigger && (state.triggerState == 2 || state.triggerState == 4)
    var raw by rememberSaveable { mutableStateOf("") }
    val valid = active && raw.isNotBlank() && raw.trim().length <= 120 && raw.trim().all { it.code in 32..126 }
    fun submit() {
        if (valid) {
            onTrigger(Proto.triggerRaw(raw.trim()))
            raw = ""
        }
    }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 20.dp)) {
        LabeledTextField("命令", raw, { raw = it }, hint = "pd cmd=18", send = ::submit)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(if (!active) "请先启动诱骗" else if (!valid && raw.isNotBlank()) "命令无效" else "", fontSize = 13.sp, color = Muted, modifier = Modifier.weight(1f))
            if (active) Action("发送", enabled = valid, icon = Glyph.Arrow, onClick = ::submit)
            else Action("前往调压", onClick = openControls)
        }
        state.triggerLogs.takeLast(40).asReversed().forEach { line ->
            Text(line, fontSize = 13.sp, fontFamily = FontFamily.Monospace, color = Muted, modifier = Modifier.padding(vertical = 3.dp))
        }
    }
}
