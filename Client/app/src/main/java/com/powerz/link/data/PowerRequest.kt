package com.powerz.link.data

import java.math.BigDecimal
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val VOLTAGE_STEP = 20
internal const val CURRENT_STEP = 50

data class PowerRequest(val index: Int, val mv: Int, val ma: Int) {
    val fixed get() = mv == 0 && ma == 0
    fun payload() = Proto.triggerRequest(index, mv, ma)

    fun validFor(pdo: TriggerPdo): Boolean {
        if (index !in 1..15 || pdo.index != index) return false
        if (fixed) return pdo.kind == 0 && pdo.maxMv > 0 && pdo.maxMa > 0
        return pdo.supportsPps && mv in pdo.lowerMv..pdo.upperMv && mv % VOLTAGE_STEP == 0 && ma in CURRENT_STEP..pdo.upperMa && ma % CURRENT_STEP == 0
    }

    companion object {
        fun decode(bytes: ByteArray): PowerRequest? {
            if (bytes.size != 6 || bytes[0].toInt() != 2) return null
            val data = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
            return PowerRequest(bytes[1].toInt() and 255, data.getShort(2).toInt() and 65535, data.getShort(4).toInt() and 65535)
        }
    }
}

internal val TriggerPdo.lowerMv get() = ((minMv + VOLTAGE_STEP - 1) / VOLTAGE_STEP) * VOLTAGE_STEP
internal val TriggerPdo.upperMv get() = maxMv / VOLTAGE_STEP * VOLTAGE_STEP
internal val TriggerPdo.upperMa get() = maxMa / CURRENT_STEP * CURRENT_STEP
internal val TriggerPdo.supportsPps get() = kind == 1 && index in 1..15 && minMv in 1..65535 && maxMv in minMv..65535 && lowerMv <= upperMv && maxMa in CURRENT_STEP..65535

internal fun TriggerPdo.initialRequest(previous: PowerRequest?): PowerRequest? {
    if (!supportsPps) return null
    return previous?.takeIf { it.validFor(this) } ?: PowerRequest(index, 5000.coerceIn(lowerMv, upperMv), upperMa)
}

internal fun parseSetpoint(text: String, min: Int, max: Int, step: Int): Int? {
    val normalized = text.trim().replace(',', '.').replace('。', '.')
    if (normalized.isEmpty() || normalized.length > 9 || normalized.any { !it.isDigit() && it != '.' }) return null
    val number = normalized.toBigDecimalOrNull() ?: return null
    val scaled = number.movePointRight(3)
    if (scaled < BigDecimal(min) || scaled > BigDecimal(max) || scaled.stripTrailingZeros().scale() > 0) return null
    return scaled.toInt().takeIf { it % step == 0 }
}
