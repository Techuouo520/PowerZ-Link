package com.powerz.link.data

import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder

data class HidReading(val sample: MeterSample, val temperatureC: Double?, val lines: PdStatus)

object HidProtocol {
    const val VENDOR = 0x5FC9
    const val PRODUCT = 0x0063
    const val REPORT_SIZE = 64
    const val ADC = 0x01
    const val PD = 0x10
    private const val HEADER = 8

    fun request(buffer: ByteBuffer, id: Int, attribute: Int) {
        buffer.clear()
        buffer.order(ByteOrder.LITTLE_ENDIAN).putInt(0x0C or ((id and 0xFF) shl 8) or (attribute shl 17))
        while (buffer.hasRemaining()) buffer.put(0)
        buffer.flip()
    }

    fun response(buffer: ByteBuffer, id: Int, attribute: Int): ByteBuffer? {
        val report = buffer.slice().order(ByteOrder.LITTLE_ENDIAN)
        if (report.remaining() < HEADER || report.remaining() > REPORT_SIZE) return null
        if ((report.get(0).toInt() and 0x7F) != 0x41 || report.get(1) != id.toByte()) return null
        val ext = report.getInt(4)
        val size = ext ushr 22
        if ((ext and 0x7FFF) != attribute || size == 0 || size > report.remaining() - HEADER) return null
        report.position(HEADER)
        report.limit(HEADER + size)
        return report.slice().order(ByteOrder.LITTLE_ENDIAN)
    }

    fun adc(payload: ByteBuffer, elapsed: Long, now: Long): HidReading? {
        if (payload.remaining() < 40) return null
        val data = payload.slice().order(ByteOrder.LITTLE_ENDIAN)
        val v = data.getInt(0) / 1_000_000.0
        val a = data.getInt(4) / 1_000_000.0
        val temp = (data.getShort(24) / 128.0).takeIf { it in -40.0..150.0 }
        fun voltage(offset: Int) = (data.getShort(offset).toInt() and 0xFFFF) / 10_000.0
        return HidReading(MeterSample(elapsed, v, a, v * a, true, now), temp, PdStatus(elapsed, v, a, voltage(26), voltage(28), voltage(30), voltage(32)))
    }

    fun events(payload: ByteBuffer): List<PdRecord> {
        val data = payload.slice().order(ByteOrder.LITTLE_ENDIAN)
        if (data.remaining() <= 12) return emptyList()
        data.position(12)
        val records = mutableListOf<PdRecord>()
        while (data.remaining() >= 6) {
            val flag = data.get().toInt() and 0xFF
            val time = data.int.toLong() and 0xFFFF_FFFFL
            val sop = data.get().toInt() and 0xFF
            if (flag == 0x45) {
                val kind = when (sop) {
                    0x11, 0x21 -> 0
                    0x12, 0x22 -> 1
                    else -> continue
                }
                records.add(PdRecord(time and 0xFF_FFFF, kind, 0, 0, "", ""))
            } else {
                val length = (flag and 0x3F) - 5
                if (length !in 2..data.remaining()) break
                val raw = ByteArray(length)
                data.get(raw)
                val type = raw[0].toInt() and 0x1F
                val count = (raw[1].toInt() ushr 4) and 7
                val kind = if (length < 2 + count * 4) 3 else 2
                records.add(PdRecord(time, kind, sop, type, "", raw.toHexString(HexFormat.UpperCase)))
            }
        }
        return records
    }
}

class HidReader(private val write: (ByteBuffer) -> Unit, private val read: (ByteBuffer) -> Unit) {
    private val tx = ByteBuffer.allocateDirect(HidProtocol.REPORT_SIZE)
    private val rx = ByteBuffer.allocateDirect(HidProtocol.REPORT_SIZE)
    private var seq = 0

    fun adc(elapsed: Long, now: Long): HidReading {
        return HidProtocol.adc(query(HidProtocol.ADC), elapsed, now) ?: throw IOException("采样不完整")
    }

    fun events(): List<PdRecord> = HidProtocol.events(query(HidProtocol.PD))

    private fun query(attribute: Int): ByteBuffer {
        val id = seq
        seq = (seq + 1) and 0xFF
        HidProtocol.request(tx, id, attribute)
        write(tx)
        if (tx.hasRemaining()) throw IOException("发送失败")
        repeat(4) {
            rx.clear()
            read(rx)
            rx.flip()
            if (rx.remaining() < 2) throw IOException("仪表无响应")
            if (rx.get(1) == id.toByte()) return HidProtocol.response(rx, id, attribute) ?: throw IOException("报文异常")
        }
        throw IOException("响应序号不符")
    }
}
