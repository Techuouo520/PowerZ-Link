package com.powerz.link

import com.powerz.link.data.MAX_CHART_SAMPLES
import com.powerz.link.data.MeterSample
import com.powerz.link.data.SampleHistory
import com.powerz.link.data.displayCurrent
import com.powerz.link.ui.ChartPlot
import com.powerz.link.ui.TimeRange
import com.powerz.link.ui.nearestIndex
import com.powerz.link.ui.niceScale
import com.powerz.link.ui.timeRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartTest {
    private fun sample(index: Int, voltage: Double = 5.0, current: Double = 1.5) = MeterSample(index * 100L, voltage, current, voltage * current, false, 1000L + index * 100L)

    @Test
    fun axisLabelsStayDistinctAtIdleAndUnderLoad() {
        for ((values, unit) in listOf(doubleArrayOf(0.00461, 0.00477) to "mV", doubleArrayOf(0.0, 0.00006) to "μV", doubleArrayOf(19.996, 20.001) to "V", doubleArrayOf(5.0, 5.0) to "V")) {
            val scale = niceScale(values, true)
            assertEquals(unit, scale.unit("V"))
            assertTrue(scale.min >= 0.0 && scale.max > scale.min)
            val labels = scale.ticks().map(scale::label)
            assertEquals(labels.size, labels.distinct().size)
        }
    }

    @Test
    fun crosshairUsesElapsedTimeAndExpiresWithTheWindow() {
        val history = listOf(30L, 130L, 870L, 1070L).map { MeterSample(it, 0.0, 0.0, 0.0, false, it) }
        assertEquals(1, nearestIndex(history, 240))
        assertEquals(2, nearestIndex(history, 815))
        assertEquals(3, nearestIndex(history, 1070))
        assertEquals(null, nearestIndex(history, 10))
        assertEquals(null, nearestIndex(emptyList(), 10))
    }

    @Test
    fun currentRespectsDirectionAndConstantSignals() {
        assertTrue(niceScale(doubleArrayOf(-1.56, 0.8), false).min < 0)
        assertTrue(niceScale(doubleArrayOf(-0.0005, 0.0003), false).min <= -0.0005)
        assertEquals(0.0, niceScale(doubleArrayOf(-0.0005, 0.0003), true).min, 1e-8)
        assertTrue(niceScale(doubleArrayOf(0.0, 0.0), true).max > 0.0)
    }

    @Test
    fun changingCurrentDirectionDoesNotChangePowerOrCancelPeaks() {
        val samples = listOf(MeterSample(0, 5.0, -2.0, -10.0, true, 10), MeterSample(1, 5.0, 2.0, 10.0, true, 11))
        val first = ChartPlot(samples, samples.timeRange(), 1)
        val reversed = ChartPlot(samples, samples.timeRange(), 1, reverse = true)
        assertEquals(-2.0, displayCurrent(samples[0].ibusA, false), 0.0)
        assertEquals(2.0, displayCurrent(samples[0].ibusA, true), 0.0)
        assertEquals(10.0, first.power.mean.single(), 0.0)
        assertEquals(10.0, reversed.power.mean.single(), 0.0)
        assertEquals(10.0, samples.first().powerMagnitude, 0.0)
        assertTrue(samples.first().powerW < 0)
    }

    @Test
    fun boundedHistoryRetainsSessionCountersAndImmutableSnapshots() {
        val history = SampleHistory()
        val earlier = history.append(sample(0))
        var data = earlier
        for (i in 1..(MAX_CHART_SAMPLES + 256)) data = history.append(sample(i))
        assertEquals(1, earlier.size)
        assertEquals(0L, earlier.first().tMs)
        assertEquals(MAX_CHART_SAMPLES, data.size)
        assertEquals(25700L, data.first().tMs)
        assertEquals(1000L, data.startAt)
        assertEquals(MAX_CHART_SAMPLES + 257L, data.count)
        assertEquals(sample(512), data[255])
        assertEquals(sample(MAX_CHART_SAMPLES + 256), data.last())
        val reset = history.append(sample(3))
        assertEquals(1, reset.size)
        assertEquals(MAX_CHART_SAMPLES, data.size)
    }

    @Test
    fun rollingRangeCanBeFrozenPannedAndZoomedAtTheGestureAnchor() {
        val range = TimeRange(0, 600_000)
        val live = range.frame(30_000, null)
        assertEquals(TimeRange(570_000, 600_000), live)
        val moved = range.transform(live, 0.5f, 0.5f, 1f)
        assertEquals(TimeRange(555_000, 585_000), moved)
        val zoom = range.transform(moved, 0.25f, 0f, 2f)
        assertEquals(15_000L, zoom.length)
        assertEquals(moved.timeAt(0.25f), zoom.timeAt(0.25f))
        assertEquals(moved, TimeRange(1000, 800_000).frame(moved.length, moved.end))
        assertEquals(0L, range.transform(moved, 0.5f, 25f, 1f).start)
        assertEquals(600_000L, range.transform(moved, 0.5f, -25f, 1f).end)
        assertEquals(2_000L, range.transform(zoom, 0.5f, 0f, 10f).length)
        assertEquals(range, range.frame(0, null))
    }

    @Test
    fun spikesUseAbsolutePowerAndSignedCurrentBeforeAggregation() {
        val samples = List(10_000) { when (it) { 2 -> sample(it, 20.0, 5.0); 3 -> sample(it, 15.0, -2.0); else -> sample(it) } }
        val range = samples.timeRange()
        val plot = ChartPlot(samples, range, 300)
        assertTrue(plot.dense && plot.size <= 300)
        assertEquals(100.0, plot.power.high[0], 1e-9)
        assertEquals(7.5, plot.power.low[0], 1e-9)
        assertEquals(-2.0, plot.current.low[0], 1e-9)
        val reverse = ChartPlot(samples, TimeRange(300, 399), 100)
        assertEquals(30.0, reverse.power.mean[0], 1e-9)
        assertEquals(30.0, reverse.power.minimum, 1e-9)
        assertEquals(-2.0, reverse.current.mean[0], 1e-9)
        assertEquals(20.0, plot.voltage.maximum, 1e-9)
        val recent = ChartPlot(samples, range.frame(30_000, null), 360)
        assertEquals(301, recent.size)
        assertEquals(5.0, recent.voltage.maximum, 1e-9)
        assertEquals(3, nearestIndex(samples, 310))
        assertEquals(-30.0, samples[3].powerW, 1e-9)
        assertEquals(30.0, samples[3].powerMagnitude, 1e-9)
    }

    @Test
    fun precomputedBucketsMatchRawSamplesAtIrregularBoundaries() {
        val store = SampleHistory()
        var data = store.append(sample(0))
        repeat(37_000) { i -> data = store.append(sample(i + 1, 4.5 + i % 19 * 0.1, (i % 53 - 24) / 10.0)) }
        val raw = data.toList()
        for (range in listOf(data.timeRange(), TimeRange(1_234_567, 2_345_678))) {
            for (reverse in listOf(false, true)) {
                val cached = ChartPlot(data, range, 321, reverse)
                val baseline = ChartPlot(raw, range, 321, reverse)
                assertEquals(baseline.size, cached.size)
                for (i in 0 until baseline.size) {
                    assertEquals(baseline.x[i], cached.x[i], 0.00001f)
                    for ((a, b) in listOf(baseline.power to cached.power, baseline.current to cached.current, baseline.voltage to cached.voltage)) {
                        assertEquals(a.low[i], b.low[i], 1e-9)
                        assertEquals(a.high[i], b.high[i], 1e-9)
                        assertEquals(a.mean[i], b.mean[i], 1e-9)
                    }
                }
            }
        }
    }

    @Test
    fun emptyGapsHaveNoFabricatedSamples() {
        val data = listOf(sample(0), sample(1000))
        assertEquals(0, ChartPlot(data, TimeRange(5000, 20_000), 200).size)
        assertEquals(1, ChartPlot(data, TimeRange(0, 20_000), 200).size)
        assertEquals(0.0f, ChartPlot(data, TimeRange(0, 20_000), 200).x[0])
    }
}
