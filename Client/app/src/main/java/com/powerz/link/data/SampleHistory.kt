package com.powerz.link.data

import java.util.RandomAccess

private const val BLOCK = 128
private const val GROUP = 8
internal const val MAX_CHART_SAMPLES = 36_000

internal class SampleHistory {
    private val blocks = ArrayDeque<SampleBlock>()
    private var tail = ArrayList<MeterSample>(BLOCK)
    private var offset = 0
    private var count = 0L
    private var startAt = 0L
    private var startTime = 0L
    private var lastTime = 0L

    fun clear() {
        blocks.clear()
        tail = ArrayList(BLOCK)
        offset = 0
        count = 0
    }

    fun append(sample: MeterSample): SampleWindow {
        if (count > 0 && sample.tMs < lastTime) clear()
        if (count == 0L) {
            startAt = sample.at
            startTime = sample.tMs
        }
        lastTime = sample.tMs
        tail.add(sample)
        if (tail.size == BLOCK) {
            blocks.addLast(SampleBlock(tail))
            tail = ArrayList(BLOCK)
        }
        count++
        if (count > MAX_CHART_SAMPLES && ++offset == BLOCK) {
            blocks.removeFirst()
            offset = 0
        }
        // Completed blocks are immutable and shared by all UI snapshots.
        return SampleWindow(blocks.toTypedArray(), tail.toList(), offset, count, startAt, startTime)
    }
}

internal class SampleWindow(
    private val blocks: Array<SampleBlock>,
    private val tail: List<MeterSample>,
    private val offset: Int,
    val count: Long,
    val startAt: Long,
    val startTime: Long,
) : AbstractList<MeterSample>(), RandomAccess {
    override val size = blocks.size * BLOCK + tail.size - offset

    override fun get(index: Int): MeterSample {
        if (index !in indices) throw IndexOutOfBoundsException(index.toString())
        val position = index + offset
        val block = blocks.getOrNull(position / BLOCK)?.samples ?: tail
        return block[position % BLOCK]
    }

    internal fun summaryAt(index: Int, endExclusive: Int): SampleSummary? {
        val position = offset + index
        if (position % GROUP != 0 || index + GROUP > endExclusive) return null
        return blocks.getOrNull(position / BLOCK)?.groups?.get(position % BLOCK / GROUP)
    }
}

internal class SampleBlock(val samples: List<MeterSample>) {
    val groups = Array(BLOCK / GROUP) { SampleSummary(samples, it * GROUP) }
}

internal class SampleSummary(samples: List<MeterSample>, start: Int) {
    val count = GROUP
    val last = samples[start + GROUP - 1].tMs
    val meanTime: Double
    val v = ChannelSummary()
    val a = ChannelSummary()
    val w = ChannelSummary()

    init {
        var time = 0L
        for (i in start until start + GROUP) {
            val sample = samples[i]
            time += sample.tMs
            v.add(sample.vbusV)
            a.add(sample.ibusA)
            w.add(sample.powerMagnitude)
        }
        meanTime = time.toDouble() / GROUP
    }
}

internal class ChannelSummary {
    var low = Double.POSITIVE_INFINITY
        private set
    var high = Double.NEGATIVE_INFINITY
        private set
    var sum = 0.0
        private set

    fun add(value: Double) {
        low = minOf(low, value)
        high = maxOf(high, value)
        sum += value
    }
}
