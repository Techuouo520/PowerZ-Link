package com.powerz.link.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.BuildConfig
import com.powerz.link.data.ConnState
import com.powerz.link.data.LinkMode
import com.powerz.link.data.LinkPrefs
import com.powerz.link.data.UiState
import com.powerz.link.notify.Island
import top.yukonga.miuix.kmp.basic.Switch
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

@Composable
fun SettingsPage(state: UiState, prefs: LinkPrefs, appearance: Int, onReverse: (Boolean) -> Unit, onMode: (LinkMode) -> Unit, onSave: (String, Int) -> Unit, onDiscover: () -> Unit, onAppearance: (Int) -> Unit) {
    var autoConnect by rememberSaveable { mutableStateOf(prefs.autoConnect) }
    var island by rememberSaveable { mutableStateOf(prefs.island) }
    var rateCode by rememberSaveable { mutableIntStateOf(prefs.rateCode) }
    var usbHz by rememberSaveable { mutableIntStateOf(prefs.usbHz) }
    val islandSupported = remember { Island.isSupported() }
    val usb = state.mode == LinkMode.USB
    val connected = state.conn == ConnState.CONNECTED
    val fixed = !usb && connected && state.server?.mode == 1
    LaunchedEffect(state.mode) {
        if (!usb && !connected && state.discovered.isEmpty()) onDiscover()
    }
    PageLayout(first = {
        Column(Modifier.fillMaxWidth()) {
            SectionHeader("连接")
            if (connected) {
                Parameter("连接方式") { Text(if (usb) "USB 直连" else "局域网", color = Muted, fontSize = 15.sp) }
            } else {
                ModeRow(state.mode, onMode)
            }
            if (usb) {
                val rates = listOf(2, 5, 10)
                Choice("读取频率", rates.map { "$it Hz" }, rates.indexOf(usbHz), !connected) {
                    usbHz = rates[it]
                    prefs.usbHz = usbHz
                }
            } else {
                val index = if (connected && state.server?.mode == 0) state.server.rateCode else rateCode
                Choice("采样率", if (fixed) listOf("HID 固定") else listOf("2 SPS", "10 SPS", "50 SPS", "1000 SPS"), if (fixed) 0 else index.coerceIn(0, 3), !connected) {
                    rateCode = it
                    prefs.rateCode = it
                }
            }
            Parameter("自动连接") {
                Switch(checked = autoConnect, onCheckedChange = {
                    autoConnect = it
                    prefs.autoConnect = it
                })
            }
            Reveal(!usb) { NetworkSettings(state, prefs, onSave, onDiscover) }
        }
    }) {
        Column(Modifier.fillMaxWidth()) {
            SectionHeader("显示")
            Appearance(appearance, onAppearance)
            Parameter("反转电流方向") { Switch(checked = LocalReverseCurrent.current, onCheckedChange = onReverse) }
            if (islandSupported) {
                Parameter("超级岛") {
                    Switch(checked = island, onCheckedChange = {
                        island = it
                        prefs.island = it
                    })
                }
            }
            Rule(Modifier.padding(vertical = 18.dp))
            KeyValueRow("PowerZ Link", BuildConfig.VERSION_NAME)
            if (usb) KeyValueRow("兼容仪表", "KM003C · USB HID")
            else KeyValueRow("服务端协议", "PZ v1 · UDP ${prefs.discoveryPort}")
        }
    }
}

@Composable
private fun Appearance(index: Int, onSelect: (Int) -> Unit) {
    val labels = listOf("浅色", "深色", "跟随系统")
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val scale = androidx.compose.ui.platform.LocalDensity.current.fontScale.coerceAtLeast(1f)
        if (maxWidth >= 274.dp * scale) {
            Parameter("外观") { TextTabs(labels, index, Modifier.width(220.dp * scale), compact = true, onSelect = onSelect) }
        } else {
            Column(Modifier.fillMaxWidth().padding(top = 10.dp)) {
                Text("外观", fontSize = 16.sp)
                TextTabs(labels, index, Modifier.fillMaxWidth(), compact = true, onSelect = onSelect)
            }
        }
    }
}

@Composable
private fun NetworkSettings(state: UiState, prefs: LinkPrefs, onSave: (String, Int) -> Unit, onDiscover: () -> Unit) {
    var host by rememberSaveable(prefs.host) { mutableStateOf(prefs.host) }
    var portText by rememberSaveable(prefs.port) { mutableStateOf(prefs.port.toString()) }
    var error by remember { mutableStateOf<String?>(null) }
    Column(Modifier.fillMaxWidth()) {
        Rule(Modifier.padding(vertical = 14.dp))
        SectionHeader("服务端") {
            if (!state.online) Action(if (state.discovering) "搜索中…" else "搜索", enabled = !state.discovering, onClick = onDiscover)
        }
        if (state.online) {
            KeyValueRow("当前", state.server?.name ?: state.address)
        } else if (!state.discovering) {
            if (state.discovered.isEmpty() && state.searched) Text("未发现服务端", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(vertical = 8.dp))
            state.discovered.forEach { server ->
                Row(Modifier.fillMaxWidth().press { onSave(server.host, server.port) }.heightIn(min = 58.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Column(Modifier.weight(1f)) {
                        Text(server.name.ifBlank { "未命名" }, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                        Text("${server.host}:${server.port}", fontSize = 13.sp, color = Muted, style = Tabular)
                    }
                    Text(if (server.connected) "在线" else "等待仪表", fontSize = 13.sp, color = Muted)
                    LineIcon(Glyph.Chevron, size = 16.dp)
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        LabeledTextField("地址", host, { host = it.trim(); error = null }, hint = "192.168.1.10")
        LabeledTextField("端口", portText, { portText = it.filter(Char::isDigit).take(5); error = null }, hint = "47820", numeric = true)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(error.orEmpty(), color = Red, fontSize = 13.sp, modifier = Modifier.weight(1f))
            Action("保存并连接", enabled = host.isNotBlank() && portText.isNotBlank()) {
                val port = portText.toIntOrNull()
                when {
                    host.any { it.isWhitespace() || it == '/' } -> error = "地址有误"
                    port == null || port !in 1..65535 -> error = "端口 1–65535"
                    else -> onSave(host, port)
                }
            }
        }
    }
}
