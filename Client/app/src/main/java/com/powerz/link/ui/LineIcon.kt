package com.powerz.link.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import top.yukonga.miuix.kmp.theme.MiuixTheme.colorScheme

enum class Glyph { Monitor, Chart, Pd, Settings, Chevron, Check, Minus, Plus, Power, Refresh, Arrow, Edit }

@Composable
fun LineIcon(icon: Glyph, modifier: Modifier = Modifier, color: Color = colorScheme.onSurfaceVariantSummary, size: Dp = 22.dp) {
    Canvas(modifier.size(size)) {
        val k = this.size.minDimension / 24f
        val stroke = Stroke(1.65f, cap = StrokeCap.Round, join = StrokeJoin.Round)
        withTransform({ scale(k, k, Offset.Zero) }) {
            val path = Path()
            fun line(x: Float, y: Float, x1: Float, y1: Float) {
                path.moveTo(x, y)
                path.lineTo(x1, y1)
            }
            when (icon) {
                Glyph.Monitor -> {
                    line(1.5f, 12f, 6f, 12f)
                    path.lineTo(9.5f, 3f)
                    path.lineTo(14.5f, 21f)
                    path.lineTo(18f, 12f)
                    path.lineTo(22.5f, 12f)
                }
                Glyph.Chart -> {
                    line(3f, 3.5f, 3f, 20f)
                    path.lineTo(21f, 20f)
                    line(6.5f, 14f, 11f, 9f)
                    path.lineTo(14.5f, 12f)
                    path.lineTo(21f, 5f)
                }
                Glyph.Pd -> {
                    line(3f, 8f, 21f, 8f)
                    path.lineTo(16.5f, 3.5f)
                    line(21f, 16f, 3f, 16f)
                    path.lineTo(7.5f, 20.5f)
                }
                Glyph.Settings -> {
                    for ((i, x) in listOf(9f, 15.5f, 7f).withIndex()) {
                        val y = 5f + i * 7
                        line(3f, y, x - 2.2f, y)
                        line(x + 2.2f, y, 21f, y)
                        drawCircle(color, 2.2f, Offset(x, y), style = stroke)
                    }
                }
                Glyph.Chevron -> {
                    line(9f, 5.5f, 15.5f, 12f)
                    path.lineTo(9f, 18.5f)
                }
                Glyph.Check -> {
                    line(4f, 12f, 9f, 17f)
                    path.lineTo(20f, 6f)
                }
                Glyph.Power -> {
                    line(12f, 2f, 12f, 11f)
                    drawArc(color, -54f, 288f, false, Offset(3.6f, 4.6f), androidx.compose.ui.geometry.Size(16.8f, 16.8f), style = stroke)
                }
                Glyph.Refresh -> {
                    drawArc(color, 22f, 294f, false, Offset(3.5f, 3.5f), androidx.compose.ui.geometry.Size(17f, 17f), style = stroke)
                    line(19f, 2f, 19f, 7f)
                    path.lineTo(14f, 7f)
                }
                Glyph.Arrow -> {
                    line(3f, 12f, 21f, 12f)
                    line(14.5f, 5.5f, 21f, 12f)
                    path.lineTo(14.5f, 18.5f)
                }
                Glyph.Edit -> {
                    line(5f, 15f, 16f, 4f)
                    path.lineTo(20f, 8f)
                    path.lineTo(9f, 19f)
                    path.lineTo(4f, 20f)
                    path.close()
                    line(13f, 7f, 17f, 11f)
                }
                Glyph.Minus, Glyph.Plus -> {
                    line(5f, 12f, 19f, 12f)
                    if (icon == Glyph.Plus) line(12f, 5f, 12f, 19f)
                }
            }
            drawPath(path, color, style = stroke)
        }
    }
}
