package com.powerz.link.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.LinkMode
import com.powerz.link.data.PdCategory
import com.powerz.link.data.PdDetail
import com.powerz.link.data.PdRecord
import com.powerz.link.data.UiState
import com.powerz.link.data.decodeEmarker
import com.powerz.link.data.decodePdRecord
import com.powerz.link.data.displayCurrent
import com.powerz.link.data.isSourceCaps
import com.powerz.link.data.sourcePdosBefore
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

private val pdClockFormatter = DateTimeFormatter.ofPattern("HH:mm:ss")

@Composable
fun PdPage(state: UiState, visible: Boolean, onClear: () -> Unit, onTrigger: (ByteArray) -> Unit, onHome: () -> Unit) {
    val events = state.pdEvents
    val tabs = listOf("调压", "报文", "线缆", "串口")
    val emarker = remember(events) { events.asReversed().takeWhile { it.kind !in 0..1 }.firstNotNullOfOrNull { decodeEmarker(it) } }
    var selectedTab by rememberSaveable(state.mode) { mutableIntStateOf(0) }
    val tab = selectedTab.coerceIn(tabs.indices)
    val pages = rememberSaveableStateHolder()
    val tools = rememberPdTools(state, emarker, onTrigger)
    Column(Modifier.fillMaxSize()) {
        TextTabs(tabs, tab, Modifier.fillMaxWidth()) { selectedTab = it }
        Rule()
        PageTransition(tab, Modifier.weight(1f).fillMaxWidth(), local = true) { target ->
            val pane = target
            pages.SaveableStateProvider(pane) {
                when (pane) {
                    0 -> OutputPage(state, tools, visible && tab == 0, onHome, onTrigger)
                    1 -> Reports(state, onClear, onHome)
                    2 -> CablePage(state, emarker, tools, onTrigger)
                    3 -> TerminalPage(state, onTrigger) { selectedTab = 0 }
                }
            }
        }
    }
}

@Composable
private fun Reports(state: UiState, onClear: () -> Unit, onHome: () -> Unit) {
    val events = state.pdEvents
    val capabilities = remember(events) { events.asReversed().takeWhile { it.kind !in 0..1 }.firstOrNull(::isSourceCaps) }
    var selected by remember { mutableStateOf<PdRecord?>(null) }
    BackHandler(selected != null) { selected = null }
    ReportLayout(first = {
        Column(Modifier.fillMaxWidth()) {
            SectionHeader("线路") {
                if (!state.online) Action("前往连接", onClick = onHome)
                else state.temperatureC?.let { Text(String.format(Locale.US, "%.1f °C", it), style = Tabular, fontSize = 14.sp, color = Muted) }
            }
            val status = state.pdStatus
            LineRow("VBUS", status?.vbusV, "IBUS", status?.let { displayCurrent(it.ibusA, LocalReverseCurrent.current) }, "A")
            LineRow("CC1", status?.cc1V, "CC2", status?.cc2V)
            if (state.mode == LinkMode.USB) LineRow("D+", status?.dpV, "D−", status?.dmV)
            if (capabilities != null) {
                val detail = remember(capabilities) { decodePdRecord(capabilities) }
                var showSource by remember { mutableStateOf(false) }
                Parameter("源端能力", Modifier.press { showSource = !showSource }) {
                    Text("${detail.objects.size} 档", fontSize = 14.sp, color = Muted)
                    Chevron(showSource)
                }
                Reveal(showSource) { ObjectRows(detail) }
            }
        }
    }) {
        item {
            SectionHeader(if (events.isEmpty()) "报文" else "报文  ${events.size}") {
                if (events.isNotEmpty()) Action("清空") {
                    selected = null
                    onClear()
                }
            }
            if (events.isEmpty()) Text("暂无报文", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(vertical = 8.dp))
        }
        items(events.asReversed()) { record ->
            val open = selected == record
            val detail = remember(record, open) {
                val caps = if (record.messageType == 2 || record.messageType == 9) sourcePdosBefore(events, record) else emptyList()
                decodePdRecord(record, caps)
            }
            MessageRow(detail, open) { selected = if (open) null else record }
        }
    }
}

@Composable
private fun LineRow(first: String, v: Double?, second: String, a: Double?, unit: String = "V") {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
        KeyValueRow(first, v?.let { "${fmtV(it)} V" } ?: "—", Modifier.weight(1f))
        KeyValueRow(second, a?.let { "${fmtA(it)} $unit" } ?: "—", Modifier.weight(1f))
    }
}

@Composable
private fun MessageRow(detail: PdDetail, open: Boolean, onClick: () -> Unit) {
    val title = if (detail.kind == 2) detail.english.replace('_', ' ') else detail.title
    val summary = when {
        detail.english == "GoodCRC" -> ""
        detail.english == "Source_Capabilities" -> "${detail.objects.size} 档"
        detail.header?.messageType == 2 && detail.objects.isNotEmpty() -> detail.objects.first().brief
        detail.summary.isNotBlank() -> detail.summary
        detail.objects.isNotEmpty() -> detail.objects.first().brief
        else -> detail.title
    }
    Column(Modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().press(action = onClick).padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(title, modifier = Modifier.weight(1f), color = if (open) colorScheme.primary else colorScheme.onSurface, fontSize = 16.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(pdClock(detail.time), style = Tabular, color = Muted, fontSize = 12.sp)
                Chevron(open)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(detail.direction, fontSize = 13.sp, color = if (detail.category == PdCategory.ERROR) Red else Muted)
                if (summary.isNotBlank() && (summary != title || detail.kind == 2)) Text(summary, fontSize = 13.sp, style = Tabular, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
        }
        Reveal(open) { MessageDetails(detail) }
        Rule()
    }
}

@Composable
private fun ObjectRows(detail: PdDetail) {
    Column(Modifier.fillMaxWidth()) {
        detail.objects.forEach { item ->
            Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                if (detail.objects.size > 1) Text("#${item.index}", fontSize = 13.sp, color = Muted, style = Tabular)
                Text(item.brief, style = Tabular, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}

@Composable
private fun MessageDetails(detail: PdDetail) {
    var fields by remember { mutableStateOf(false) }
    val header = detail.header
    Column(Modifier.fillMaxWidth().padding(bottom = 8.dp)) {
        if (header != null) {
            val version = when (header.specRevision) { 0 -> "PD 1.0"; 1 -> "PD 2.0"; 2 -> "PD 3.x"; else -> "保留" }
            Text("${detail.sopShort}   ·   ID ${header.messageId}   ·   $version", fontSize = 13.sp, style = Tabular, color = Muted)
        }
        if (detail.objects.isNotEmpty() && (detail.objects.size > 1 || detail.header?.messageType != 2)) {
            Spacer(Modifier.height(8.dp))
            ObjectRows(detail)
        }
        if (detail.rawHex.isNotBlank()) {
            Spacer(Modifier.height(10.dp))
            SelectionContainer {
                Text(detail.rawHex, fontSize = 13.sp, lineHeight = 20.sp, fontFamily = FontFamily.Monospace, color = Muted)
            }
        }
        if (header != null) {
            Parameter("字段详情", Modifier.press { fields = !fields }) {
                Text(header.hex, fontFamily = FontFamily.Monospace, fontSize = 13.sp, color = colorScheme.primary)
                Chevron(fields)
            }
            Reveal(fields) {
                Column(Modifier.fillMaxWidth()) {
                    KeyValueRow("报文头", header.binary)
                    KeyValueRow("类型", "${categoryLabel(detail.category)} · ${header.messageType}")
                    KeyValueRow("对象数", header.numObjects.toString())
                    if (detail.sopShort == "SOP") KeyValueRow("角色", (if (header.powerRole == 1) "Source" else "Sink") + (if (header.dataRole == 1) " · DFP" else " · UFP"))
                    detail.objects.forEach { item ->
                        Spacer(Modifier.height(8.dp))
                        Text("#${item.index}  ${item.detail}", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        Text(item.hex, fontSize = 13.sp, fontFamily = FontFamily.Monospace, color = colorScheme.primary)
                        Text(item.binary, fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = Muted)
                    }
                }
            }
        }
    }
}

private fun categoryLabel(category: PdCategory): String = when (category) {
    PdCategory.CONTROL -> "控制报文"
    PdCategory.DATA -> "数据报文"
    PdCategory.EXTENDED -> "扩展报文"
    PdCategory.EVENT -> "事件"
    PdCategory.ERROR -> "错误"
}

fun pdClock(timestamp: Long): String = Instant.ofEpochMilli(timestamp).atZone(ZoneId.systemDefault()).format(pdClockFormatter)
