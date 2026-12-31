package com.powerz.link.ui

import com.powerz.link.data.MeterSample
import com.powerz.link.data.displayCurrent
import com.powerz.link.data.SampleWindow
import com.powerz.link.data.ChannelSummary
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.roundToLong

internal const val DEFAULT_SPAN = 30_000L
internal const val MIN_SPAN = 2_000L

internal data class TimeRange(val start: Long, val end: Long) {
    val length: Long get() = (end - start).coerceAtLeast(1L)
    fun timeAt(fraction: Float) = start + (length * fraction.coerceIn(0f, 1f).toDouble()).roundToLong()
    fun fraction(time: Long) = ((time - start).toDouble() / length).toFloat().coerceIn(0f, 1f)

    fun frame(span: Long, right: Long?): TimeRange {
        if (span == 0L || span >= length) return this
        val width = span.coerceIn(minOf(length, MIN_SPAN), length)
        val stop = (right ?: end).coerceIn(start + width, end)
        return TimeRange(stop - width, stop)
    }

    fun transform(visible: TimeRange, pivot: Float, pan: Float, zoom: Float): TimeRange {
        val ratio = pivot.coerceIn(0f, 1f)
        val width = (visible.length.toDouble() / zoom.coerceIn(0.1f, 10f)).roundToLong().coerceIn(minOf(length, MIN_SPAN), length)
        val right = visible.timeAt(ratio) + ((1.0 - ratio - pan) * width).roundToLong()
        return frame(width, right)
    }
}

internal fun List<MeterSample>.timeRange() = TimeRange(first().tMs, maxOf(first().tMs + 1L, last().tMs))

internal fun List<MeterSample>.lowerBound(time: Long): Int {
    var low = 0
    var high = size
    while (low < high) {
        val mid = (low + high) ushr 1
        if (this[mid].tMs < time) low = mid + 1 else high = mid
    }
    return low
}

internal fun nearestIndex(history: List<MeterSample>, target: Long): Int? {
    if (history.isEmpty() || target < history.first().tMs || target > history.last().tMs) return null
    val after = history.lowerBound(target).coerceAtMost(history.lastIndex)
    val before = (after - 1).coerceAtLeast(0)
    return if (target - history[before].tMs < history[after].tMs - target) before else after
}


internal class BucketSeries(capacity: Int) {
    val low = DoubleArray(capacity)
    val high = DoubleArray(capacity)
    val mean = DoubleArray(capacity)
    var minimum = Double.POSITIVE_INFINITY
        private set
    var maximum = Double.NEGATIVE_INFINITY
        private set

    fun merge(index: Int, count: Int, added: Int, group: ChannelSummary, reverse: Boolean = false) {
        val min = if (reverse) -group.high else group.low
        val max = if (reverse) -group.low else group.high
        minimum = minOf(minimum, min)
        maximum = maxOf(maximum, max)
        low[index] = if (count == 0) min else minOf(low[index], min)
        high[index] = if (count == 0) max else maxOf(high[index], max)
        mean[index] = (mean[index] * count + displayCurrent(group.sum, reverse)) / (count + added)
    }

    fun include(index: Int, count: Int, value: Double) {
        minimum = minOf(minimum, value)
        maximum = maxOf(maximum, value)
        if (count == 1) {
            low[index] = value
            high[index] = value
            mean[index] = value
        } else {
            low[index] = minOf(low[index], value)
            high[index] = maxOf(high[index], value)
            mean[index] += (value - mean[index]) / count
        }
    }
}

internal class ChartPlot(history: List<MeterSample>, val range: TimeRange, columns: Int, reverse: Boolean = false) {
    private val first = history.lowerBound(range.start)
    private val after = history.lowerBound(range.end + 1)
    private val capacity = minOf(after - first, columns.coerceAtLeast(1))
    val x = FloatArray(capacity)
    val voltage = BucketSeries(capacity)
    val current = BucketSeries(capacity)
    val power = BucketSeries(capacity)
    val dense = after - first > capacity
    val size: Int

    init {
        var bin = -1
        var count = 0
        var index = -1
        val window = (history as? SampleWindow)?.takeIf { dense }
        var i = first
        while (i < after) {
            val sample = history[i]
            val fraction = range.fraction(sample.tMs)
            val column = if (dense) (fraction * capacity).toInt().coerceAtMost(capacity - 1) else i - first
            if (bin != column) {
                bin = column
                index++
                count = 0
            }
            // Only merge blocks fully contained by the same time bucket.
            val group = window?.summaryAt(i, after)
            if (group != null && (range.fraction(group.last) * capacity).toInt().coerceAtMost(capacity - 1) == bin) {
                val center = ((group.meanTime - range.start) / range.length).toFloat()
                x[index] += (center - x[index]) * group.count / (count + group.count)
                voltage.merge(index, count, group.count, group.v)
                current.merge(index, count, group.count, group.a, reverse)
                power.merge(index, count, group.count, group.w)
                count += group.count
                i += group.count
                continue
            }
            i++
            count++
            x[index] += (fraction - x[index]) / count
            voltage.include(index, count, sample.vbusV)
            current.include(index, count, displayCurrent(sample.ibusA, reverse))
            power.include(index, count, sample.powerMagnitude)
        }
        size = index + 1
    }
}

internal data class AxisScale(val min: Double, val max: Double, val step: Double) {
    val factor = when {
        maxOf(abs(min), abs(max)) < 0.001 -> 1_000_000.0
        maxOf(abs(min), abs(max)) < 0.1 -> 1000.0
        else -> 1.0
    }
    private val precision = ceil(-log10(step * factor) - 1e-9).toInt().coerceIn(0, 6)
    fun unit(base: String): String = when (factor) { 1_000_000.0 -> "μ$base"; 1000.0 -> "m$base"; else -> base }
    fun label(value: Double): String = String.format(Locale.US, "%.${precision}f", if (abs(value) < step * 0.001) 0.0 else value * factor)

    fun ticks(): List<Double> {
        if (step <= 0.0) return listOf(min)
        val result = ArrayList<Double>()
        var value = min
        while (value <= max + step * 0.5 && result.size < 12) {
            result.add(value)
            value += step
        }
        return result
    }
}

internal fun niceScale(values: DoubleArray, nonNegative: Boolean): AxisScale {
    return niceScale(values.minOrNull() ?: 0.0, values.maxOrNull() ?: 1.0, nonNegative)
}

internal fun niceScale(rawMin: Double, rawMax: Double, nonNegative: Boolean): AxisScale {
    if (!rawMin.isFinite() || !rawMax.isFinite()) return AxisScale(0.0, 1.0, 0.5)
    val floorZero = nonNegative || rawMin >= 0.0
    var min = if (floorZero) rawMin.coerceAtLeast(0.0) else rawMin
    var max = rawMax.coerceAtLeast(min)
    if (abs(max - min) < 1e-10) {
        val padding = if (abs(max) < 1e-10) 1.0 else abs(max) * 0.1
        min -= padding
        max += padding
    }
    if (floorZero) min = min.coerceAtLeast(0.0)
    val step = niceNumber((max - min) / 4.0).coerceAtLeast(if (max < 0.1) 1e-9 else 1e-6)
    val niceMin = (floor(min / step) * step).let { if (floorZero) it.coerceAtLeast(0.0) else it }
    val niceMax = ceil(max / step) * step
    return AxisScale(niceMin, niceMax, step)
}

private fun niceNumber(value: Double): Double {
    if (value <= 0.0 || value.isNaN() || value.isInfinite()) return 1.0
    val exponent = floor(log10(value))
    val fraction = value / 10.0.pow(exponent)
    val niceFraction = when {
        fraction < 1.5 -> 1.0
        fraction < 3.0 -> 2.0
        fraction < 7.0 -> 5.0
        else -> 10.0
    }
    return niceFraction * 10.0.pow(exponent)
}
