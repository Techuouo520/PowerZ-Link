package com.powerz.link.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.powerz.link.data.LinkMode
import com.powerz.link.data.ServerInfo
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

val LocalReverseCurrent = compositionLocalOf { false }
val LocalWide = staticCompositionLocalOf { false }
val LocalCompact = staticCompositionLocalOf { false }
val LocalHeight = staticCompositionLocalOf<Dp> { 800.dp }
val LocalTall = staticCompositionLocalOf { false }
val Tabular = TextStyle(fontFeatureSettings = "tnum,lnum")
val Orange: Color @Composable get() = if (colorScheme.surface.luminance() < 0.4f) Color(0xFFE5B26C) else Color(0xFF92540B)
val Red: Color @Composable get() = if (colorScheme.surface.luminance() < 0.4f) Color(0xFFFFA09A) else Color(0xFFAC3933)
val Muted: Color @Composable get() = colorScheme.onSurfaceVariantSummary

private fun decimal(pattern: String) = ThreadLocal.withInitial { DecimalFormat(pattern, DecimalFormatSymbols.getInstance(Locale.US)) }
private val precise = decimal("0.000")
private val power = decimal("0.00")

fun fmtV(value: Double): String = precise.get()?.format(if (kotlin.math.abs(value) < 0.0005) 0.0 else value) ?: "—"
fun fmtA(value: Double): String = fmtV(value)
fun fmtW(value: Double): String = power.get()?.format(if (kotlin.math.abs(value) < 0.005) 0.0 else value) ?: "—"

fun rateHz(code: Int): Int = when (code) {
    0 -> 2
    1 -> 10
    2 -> 50
    3 -> 1000
    else -> 0
}

fun rateLabel(info: ServerInfo?): String {
    if (info == null) return "—"
    if (info.mode == 1 || info.rateCode == 0xFF) return "固定"
    return "${rateHz(info.rateCode)} SPS"
}

fun modeLabel(info: ServerInfo?): String = when (info?.mode) {
    0 -> "USB Vendor"
    1 -> "USB HID"
    else -> "等待仪表"
}

@Composable
fun PageLayout(first: @Composable () -> Unit, split: Boolean = LocalWide.current, firstWeight: Float = 1f, rest: @Composable () -> Unit) {
    if (split) {
        Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(26.dp)) {
            Column(Modifier.weight(firstWeight).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) { first() }
            Box(Modifier.width(1.dp).fillMaxHeight().background(colorScheme.dividerLine))
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) { rest() }
        }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            first()
            Rule(Modifier.padding(vertical = 18.dp))
            rest()
        }
    }
}

@Composable
fun ReportLayout(first: @Composable () -> Unit, rest: LazyListScope.() -> Unit) {
    val padding = PaddingValues(bottom = 24.dp)
    if (LocalWide.current) {
        Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(26.dp)) {
            LazyColumn(Modifier.weight(1f), contentPadding = padding) { item { first() } }
            Box(Modifier.width(1.dp).fillMaxHeight().background(colorScheme.dividerLine))
            LazyColumn(Modifier.weight(1f), contentPadding = padding, content = rest)
        }
    } else {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
            item { first() }
            item { Rule(Modifier.padding(vertical = 18.dp)) }
            rest()
        }
    }
}

@Composable
fun Modifier.press(enabled: Boolean = true, action: () -> Unit): Modifier {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val amount by animateFloatAsState(if (pressed && enabled) 1f else 0f, tween(if (pressed) 85 else 125), label = "press")
    return graphicsLayer {
        alpha = 1f - 0.28f * amount
        scaleX = 1f - 0.016f * amount
        scaleY = scaleX
        shadowElevation = 0f
    }.clickable(interactionSource = source, indication = null, enabled = enabled, role = Role.Button, onClick = action)
}

@Composable
fun Rule(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(0.75.dp).background(colorScheme.dividerLine))
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = colorScheme.onSurface, letterSpacing = (-0.25).sp)
}

@Composable
fun SectionHeader(text: String, trailing: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        SectionTitle(text, Modifier.weight(1f))
        trailing()
    }
}

@Composable
fun Action(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, primary: Boolean = false, icon: Glyph? = null, onClick: () -> Unit) {
    val tint by animateColorAsState(if (enabled) colorScheme.primary else Muted, tween(150), label = "action")
    Row(modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).press(enabled, onClick), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) LineIcon(icon, color = tint, size = 18.dp)
        Text(text, fontSize = 15.sp, color = tint, maxLines = 1, fontWeight = if (primary) FontWeight.SemiBold else FontWeight.Medium)
    }
}

@Composable
fun TextTabs(labels: List<String>, index: Int, modifier: Modifier = Modifier, compact: Boolean = false, onSelect: (Int) -> Unit) {
    val position by animateFloatAsState(index.coerceAtLeast(0).toFloat(), tween(190), label = "tab")
    val opacity by animateFloatAsState(if (index >= 0) 1f else 0f, tween(140), label = "tab line")
    BoxWithConstraints(modifier.selectableGroup()) {
        val cell = constraints.maxWidth.toFloat() / labels.size
        val length = if (compact) 16.dp else 24.dp
        Row(Modifier.fillMaxWidth()) {
            labels.forEachIndexed { i, label ->
                val selected = index == i
                val color by animateColorAsState(if (selected) colorScheme.primary else Muted, tween(150), label = "tab tint")
                val source = remember { MutableInteractionSource() }
                val pressed by source.collectIsPressedAsState()
                val scale by animateFloatAsState(if (pressed) 0.965f else 1f, tween(110), label = "tab press")
                Box(Modifier.weight(1f).height(48.dp).selectable(selected, interactionSource = source, indication = null, role = Role.Tab) { if (!selected) onSelect(i) }, contentAlignment = Alignment.Center) {
                    Text(label, modifier = Modifier.graphicsLayer { scaleX = scale; scaleY = scale }, fontSize = if (compact) 13.sp else 16.sp, maxLines = 1, color = color, fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal)
                }
            }
        }
        Box(Modifier.align(Alignment.BottomStart).offset { IntOffset(((position + 0.5f) * cell - length.toPx() / 2f).roundToInt(), -4.dp.roundToPx()) }.width(length).height(2.dp).graphicsLayer { alpha = opacity }.background(colorScheme.primary))
    }
}

@Composable
fun Reveal(open: Boolean, content: @Composable () -> Unit) {
    AnimatedVisibility(open, enter = expandVertically(tween(220), expandFrom = Alignment.Top) + fadeIn(tween(165, 25)), exit = shrinkVertically(tween(220), shrinkTowards = Alignment.Top) + fadeOut(tween(145))) { content() }
}

@Composable
fun Chevron(expanded: Boolean) {
    val angle by animateFloatAsState(if (expanded) 90f else 0f, tween(180), label = "expand")
    LineIcon(Glyph.Chevron, Modifier.rotate(angle), size = 17.dp)
}

@Composable
fun Parameter(label: String, modifier: Modifier = Modifier, trailing: @Composable () -> Unit) {
    Row(modifier.fillMaxWidth().heightIn(min = 50.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(label, Modifier.weight(1f), fontSize = 16.sp, color = colorScheme.onSurface)
        trailing()
    }
}

@Composable
fun KeyValueRow(label: String, value: String, modifier: Modifier = Modifier) {
    Row(modifier.fillMaxWidth().heightIn(min = 36.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, fontSize = 14.sp, color = Muted)
        Text(value, modifier = Modifier.weight(1f), fontSize = 15.sp, fontWeight = FontWeight.Medium, style = Tabular, textAlign = TextAlign.End, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun ModeRow(mode: LinkMode, onMode: (LinkMode) -> Unit) {
    Parameter("连接方式") {
        TextTabs(listOf("USB 直连", "局域网"), mode.ordinal, Modifier.width(174.dp)) { onMode(LinkMode.entries[it]) }
    }
}

@Composable
fun Choice(label: String, items: List<String>, selected: Int, enabled: Boolean = true, onChoose: (Int) -> Unit) {
    var expanded by remember(enabled) { mutableStateOf(false) }
    val value = items.getOrNull(selected).orEmpty()
    val requester = remember { BringIntoViewRequester() }
    LaunchedEffect(expanded) {
        if (expanded) {
            delay(150)
            requester.bringIntoView()
        }
    }
    Parameter(label, Modifier.semantics { stateDescription = if (expanded) "已展开" else "已收起" }.press(enabled) { expanded = !expanded }) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            val alpha by animateFloatAsState(if (expanded) 0f else 1f, tween(125), label = "choice")
            Text(value, style = Tabular, fontSize = 15.sp, color = Muted, modifier = Modifier.graphicsLayer { this.alpha = alpha }, maxLines = 1)
            if (enabled) Chevron(expanded)
        }
    }
    Reveal(expanded) {
        Column(Modifier.fillMaxWidth().bringIntoViewRequester(requester).selectableGroup()) {
            Rule()
            items.forEachIndexed { index, entry ->
                val active = index == selected
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(active, role = Role.RadioButton, interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = {
                    expanded = false
                    onChoose(index)
                }).padding(start = 14.dp, end = 3.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(entry, Modifier.weight(1f), fontSize = 15.sp, style = Tabular, color = if (active) colorScheme.primary else colorScheme.onSurface)
                    if (active) LineIcon(Glyph.Check, color = colorScheme.primary, size = 18.dp)
                }
            }
            Rule()
        }
    }
}

@Composable
fun LabeledTextField(title: String, value: String, onValueChange: (String) -> Unit, hint: String = "", numeric: Boolean = false, send: (() -> Unit)? = null) {
    val focus = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().heightIn(min = 50.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(title, fontSize = 16.sp, color = if (focused) colorScheme.primary else colorScheme.onSurface)
        BasicTextField(value = value, onValueChange = onValueChange, singleLine = true,
            modifier = Modifier.weight(1f).onFocusChanged { focused = it.isFocused },
            textStyle = Tabular.copy(color = colorScheme.onSurface, fontSize = 16.sp, textAlign = TextAlign.End),
            keyboardOptions = KeyboardOptions(keyboardType = if (numeric) KeyboardType.Number else KeyboardType.Uri, imeAction = if (send == null) ImeAction.Done else ImeAction.Send),
            keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }, onSend = { send?.invoke(); focus.clearFocus() }),
            cursorBrush = SolidColor(colorScheme.primary),
            decorationBox = { inner ->
                Box(Modifier.fillMaxWidth().heightIn(min = 48.dp), contentAlignment = Alignment.CenterEnd) {
                    if (value.isEmpty()) Text(hint, fontSize = 15.sp, color = Muted)
                    inner()
                }
            },
        )
    }
    Rule()
}
