package com.powerz.link.ui

import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutLinearInEasing
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.powerz.link.data.ConnState
import com.powerz.link.data.LinkMode
import com.powerz.link.data.LinkPrefs
import com.powerz.link.data.LinkRepository
import com.powerz.link.data.LinkService
import com.powerz.link.data.UdpDiscovery
import com.powerz.link.data.UiState
import kotlinx.coroutines.launch
import top.yukonga.miuix.kmp.basic.Scaffold
import top.yukonga.miuix.kmp.basic.Text
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

private enum class Screen(val label: String, val title: String, val icon: Glyph) {
    Meter("监测", "PowerZ Link", Glyph.Monitor),
    Chart("图表", "图表", Glyph.Chart),
    Pd("PD", "USB PD", Glyph.Pd),
    Settings("设置", "设置", Glyph.Settings),
}

@Composable
fun AppRoot() {
    val liveState = LinkRepository.state.collectAsStateWithLifecycle()
    val live by liveState
    val state by remember { derivedStateOf(structuralEqualityPolicy()) { live.copy(history = emptyList(), latest = null, lastSampleAt = 0, pdStatus = null, temperatureC = null, pdEvents = emptyList(), triggerLogs = emptyList()) } }
    val pdState by remember { derivedStateOf(structuralEqualityPolicy()) { live.copy(history = emptyList(), latest = null, lastSampleAt = 0) } }
    val context = LocalContext.current
    val prefs = remember { LinkPrefs(context) }
    val scope = rememberCoroutineScope()
    var page by rememberSaveable { mutableIntStateOf(0) }
    val pages = rememberSaveableStateHolder()
    var appearance by rememberSaveable { mutableIntStateOf(prefs.appearance) }
    var reverseCurrent by remember { mutableStateOf(prefs.reverseCurrent) }
    val dark = appearance == 1 || (appearance == 2 && isSystemInDarkTheme())
    val activity = context as? ComponentActivity

    LaunchedEffect(Unit) {
        var shown: Toast? = null
        LinkRepository.events.collect { message ->
            shown?.cancel()
            shown = Toast.makeText(context, message, Toast.LENGTH_SHORT).also { it.show() }
        }
    }

    BackHandler(enabled = page != 0) { page = 0 }

    DisposableEffect(dark, activity) {
        activity?.enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT) { dark },
            navigationBarStyle = SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT) { dark },
        )
        activity?.window?.isNavigationBarContrastEnforced = false
        onDispose { }
    }

    fun chooseMode(mode: LinkMode) {
        if (state.conn == ConnState.CONNECTED || mode == state.mode) return
        if (state.conn != ConnState.IDLE) LinkService.stop(context)
        prefs.mode = mode
        LinkRepository.update { it.clearSession().copy(mode = mode) }
    }

    fun connectTo(host: String, port: Int) {
        val same = state.mode == LinkMode.LAN && host == prefs.host && port == prefs.port && state.conn == ConnState.CONNECTED
        prefs.mode = LinkMode.LAN
        prefs.host = host
        prefs.port = port
        if (!same) {
            LinkRepository.setDiscovered(emptyList())
            LinkService.updateTarget(context)
        }
        page = 0
    }

    fun discover() {
        if (state.mode != LinkMode.LAN || state.discovering || state.online) return
        LinkRepository.setDiscovering(true)
        scope.launch {
            try {
                val found = UdpDiscovery.discover(prefs.discoveryPort)
                LinkRepository.update { it.copy(discovered = found, searched = true) }
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                LinkRepository.update { it.copy(discovered = emptyList(), searched = true) }
            } finally {
                LinkRepository.setDiscovering(false)
            }
        }
    }

    PowerZTheme(dark) {
        Scaffold(contentWindowInsets = WindowInsets(0)) {
            BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout))) {
                val wide = maxWidth >= 700.dp || (maxWidth >= 666.dp && maxHeight < 480.dp)
                CompositionLocalProvider(LocalReverseCurrent provides reverseCurrent, LocalWide provides wide, LocalCompact provides (maxHeight < 520.dp), LocalHeight provides maxHeight, LocalTall provides (wide && maxHeight > maxWidth * 1.12f)) {
                    Row(Modifier.fillMaxSize()) {
                        if (wide) {
                            Navigation(page) { page = it }
                            Box(Modifier.width(0.75.dp).fillMaxHeight().background(colorScheme.dividerLine))
                        }
                        Column(Modifier.weight(1f).fillMaxHeight().imePadding(), horizontalAlignment = Alignment.CenterHorizontally) {
                            PageTransition(page, Modifier.weight(1f).widthIn(max = 1150.dp).fillMaxWidth()) { target ->
                                pages.SaveableStateProvider(target) {
                                    Column(Modifier.fillMaxSize().padding(horizontal = if (wide) 28.dp else 22.dp)) {
                                        Header(Screen.entries[target].title, state)
                                        when (Screen.entries[target]) {
                                            Screen.Meter -> HomePage(live, prefs, onMode = ::chooseMode, onConnect = {
                                                when {
                                                    state.conn != ConnState.IDLE -> LinkService.stop(context)
                                                    state.mode == LinkMode.LAN && prefs.host.isBlank() -> page = 3
                                                    else -> LinkService.start(context)
                                                }
                                            }, onReconnect = { LinkService.reconnect(context) }, onChart = { page = 1 }, onSettings = { page = 3 })
                                            Screen.Chart -> ChartPage(liveState, onHome = { page = 0 })
                                            Screen.Pd -> PdPage(pdState, visible = page == Screen.Pd.ordinal, onClear = LinkRepository::clearPdEvents, onTrigger = { LinkService.trigger(context, it) }, onHome = { page = 0 })
                                            Screen.Settings -> SettingsPage(state, prefs, appearance, onReverse = { reverseCurrent = it; prefs.reverseCurrent = it }, onMode = ::chooseMode, onSave = ::connectTo, onDiscover = ::discover, onAppearance = {
                                                appearance = it
                                                prefs.appearance = it
                                            })
                                        }
                                    }
                                }
                            }
                            if (!wide) {
                                Rule()
                                Navigation(page) { page = it }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Navigation(page: Int, onChange: (Int) -> Unit) {
    if (LocalWide.current) {
        Column(Modifier.fillMaxHeight().width(76.dp).selectableGroup(), verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically)) {
            Screen.entries.forEach { screen -> NavItem(screen, page, Modifier.fillMaxWidth(), onChange) }
        }
    } else {
        Row(Modifier.fillMaxWidth().selectableGroup()) {
            Screen.entries.forEach { screen -> NavItem(screen, page, Modifier.weight(1f), onChange) }
        }
    }
}

@Composable
private fun NavItem(screen: Screen, page: Int, modifier: Modifier, onChange: (Int) -> Unit) {
    val active = page == screen.ordinal
    val color by animateColorAsState(if (active) colorScheme.primary else Muted, tween(165), label = "navigation")
    val highlight by animateFloatAsState(if (active) 1f else 0f, tween(190), label = "highlight")
    Column(modifier.heightIn(min = 63.dp).selectable(active, interactionSource = remember { MutableInteractionSource() }, indication = null, role = Role.Tab, onClick = { onChange(screen.ordinal) }), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically)) {
        LineIcon(screen.icon, Modifier.graphicsLayer { scaleX = 1f + highlight * 0.06f; scaleY = scaleX; translationY = -highlight * 1.dp.toPx() }, color = color, size = 23.dp)
        Text(screen.label, color = color, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal, fontSize = 12.sp)
    }
}

@Composable
private fun Header(title: String, state: UiState) {
    val status = when {
        state.online -> "已连接"
        state.conn == ConnState.CONNECTED -> "等待仪表"
        state.conn == ConnState.CONNECTING -> "连接中"
        state.conn == ConnState.ERROR || state.conn == ConnState.RECONNECTING -> "重连中"
        else -> "未连接"
    }
    Row(Modifier.fillMaxWidth().heightIn(min = if (LocalCompact.current) 54.dp else 76.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        Text(title, Modifier.weight(1f), fontSize = if (LocalCompact.current) 22.sp else 27.sp, letterSpacing = (-0.8).sp, fontWeight = FontWeight.SemiBold)
        Text(status, fontSize = 13.sp, color = Muted)
    }
}

@Composable
internal fun PageTransition(index: Int, modifier: Modifier, local: Boolean = false, content: @Composable (Int) -> Unit) {
    val offset = with(LocalDensity.current) { if (local) 12.dp.roundToPx() else 22.dp.roundToPx() }
    val enterTime = if (local) 190 else 245
    val exitTime = if (local) 100 else 125
    AnimatedContent(targetState = index, modifier = modifier, transitionSpec = {
        val distance = if (targetState > initialState) offset else -offset
        val enter = slideInHorizontally(tween(enterTime, easing = LinearOutSlowInEasing)) { distance } + fadeIn(tween(enterTime - 60, 60, LinearOutSlowInEasing))
        val exit = slideOutHorizontally(tween(exitTime, easing = FastOutLinearInEasing)) { -distance / 2 } + fadeOut(tween(exitTime - 20))
        (enter togetherWith exit).using(null)
    }, label = "navigation") { page -> content(page) }
}
