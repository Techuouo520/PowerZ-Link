package com.powerz.link.data

import java.io.Closeable
import java.io.IOException
import java.math.RoundingMode

internal interface CdcPort : Closeable {
    fun write(bytes: ByteArray)
    fun read(buffer: ByteArray, timeoutMs: Int): Int
}

internal object CdcProtocol {
    private val fixed = Regex("""^Fixed\s*:\s*([0-9.]+)\s*V\s+([0-9.]+)\s*A(?:\s.*)?$""", RegexOption.IGNORE_CASE)
    private val pps = Regex("""^PPS\s*:\s*([0-9.]+)\s*V?\s*[-~–]\s*([0-9.]+)\s*V\s+([0-9.]+)\s*A(?:\s.*)?$""", RegexOption.IGNORE_CASE)

    fun config(payload: ByteArray): String? {
        if (payload.size != 4 || payload[0].toInt() !in listOf(0, 5)) return null
        val type = payload[1].toInt()
        val em = payload[2].toInt()
        val sink = payload[3].toInt()
        if (type !in 0..3 || em !in 0..2 || sink !in 0..1) return null
        return "pdm set type=$type,em=$em,sink=$sink"
    }

    fun request(target: PowerRequest, pdos: List<TriggerPdo>): String? {
        if (pdos.none(target::validFor)) return null
        return if (target.fixed) "pd req=${target.index}" else "pd req=${target.index},volt=${target.mv},cur=${target.ma}"
    }

    fun parsePdo(line: String, index: Int): TriggerPdo? {
        if (index !in 1..15) return null
        val text = line.trim()
        val simple = fixed.matchEntire(text)
        val values = (simple ?: pps.matchEntire(text) ?: return null).groupValues
        val min = milli(values[1]) ?: return null
        val max = if (simple != null) min else milli(values[2]) ?: return null
        val ma = milli(values.last()) ?: return null
        if (min > max) return null
        return TriggerPdo(index, if (simple != null) 0 else 1, min, max, ma)
    }

    private fun milli(number: String): Int? {
        val raw = number.toBigDecimalOrNull()?.movePointRight(3)?.setScale(0, RoundingMode.HALF_UP) ?: return null
        return if (raw.signum() > 0 && raw <= 65535.toBigDecimal()) raw.toInt() else null
    }

    fun line(command: String): ByteArray {
        if (command.length !in 1..120 || command.any { it.code !in 32..126 }) throw IOException("串口命令无效")
        return (command + "\r\n").toByteArray(Charsets.US_ASCII)
    }
}

internal class CdcLines {
    private val text = StringBuilder()
    fun consume(buffer: ByteArray, length: Int, emit: (String) -> Unit) {
        if (length !in 0..buffer.size) throw IOException("串口数据异常")
        for (index in 0 until length) {
            val ch = buffer[index].toInt() and 255
            when (ch) {
                10, 13 -> {
                    val line = text.toString().trim()
                    text.clear()
                    if (line.isNotEmpty()) emit(line)
                }
                9, in 32..126 -> {
                    if (text.length >= 2048) throw IOException("串口行过长")
                    text.append(ch.toChar())
                }
            }
        }
    }
}
