package com.powerz.link.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import top.yukonga.miuix.kmp.theme.LocalContentColor
import top.yukonga.miuix.kmp.theme.MiuixTheme
import top.yukonga.miuix.kmp.theme.darkColorScheme
import top.yukonga.miuix.kmp.theme.lightColorScheme

@Composable
fun PowerZTheme(dark: Boolean, content: @Composable () -> Unit) {
    val colors = remember(dark) {
        val accent = if (dark) Color(0xFF9BBEE4) else Color(0xFF2C5F8D)
        val paper = if (dark) Color(0xFF1B1C1B) else Color(0xFFFAF9F6)
        val ink = if (dark) Color(0xFFF1F0EB) else Color(0xFF1B1C1A)
        val muted = if (dark) Color(0xFFAFB0AB) else Color(0xFF666863)
        val line = if (dark) Color(0xFF383A37) else Color(0xFFE0E0DA)
        val base = if (dark) darkColorScheme() else lightColorScheme()
        base.copy(
            primary = accent, primaryVariant = accent, onPrimary = paper,
            surface = paper, background = paper, surfaceContainer = paper, surfaceVariant = paper,
            onSurface = ink, onBackground = ink, onSurfaceContainer = ink, onSurfaceVariantActions = muted, onSurfaceVariantSummary = muted,
            secondaryVariant = line, secondaryContainer = line, dividerLine = line,
            disabledOnSurface = if (dark) Color(0xFF74766F) else Color(0xFF93958F),
        )
    }
    MiuixTheme(colors = colors) {
        CompositionLocalProvider(LocalContentColor provides colors.onBackground, content = content)
    }
}
