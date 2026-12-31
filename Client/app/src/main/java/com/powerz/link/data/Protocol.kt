package com.powerz.link.data

import java.io.DataInputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

fun displayCurrent(amps: Double, reverse: Boolean): Double = if (reverse) -amps else amps

data class MeterSample(val tMs: Long, val vbusV: Double, val ibusA: Double, val powerW: Double, val hid: Boolean, val at: Long) {
    val powerMagnitude: Double get() = kotlin.math.abs(powerW)
}

data class Telemetry(val tMs: Long, val tempC: Double, val valid: Boolean)

data class PdStatus(val tMs: Long, val vbusV: Double, val ibusA: Double, val cc1V: Double, val cc2V: Double, val dpV: Double? = null, val dmV: Double? = null)

data class PdRecord(val tMs: Long, val kind: Int, val sop: Int, val messageType: Int, val text: String, val rawHex: String, val at: Long = 0L)

data class TriggerPdo(val index: Int, val kind: Int, val minMv: Int, val maxMv: Int, val maxMa: Int)

data class TriggerState(val state: Int, val text: String)

data class SampleBatch(val rateCode: Int, val samples: List<MeterSample>)

data class ServerInfo(val name: String, val firmware: String, val rateCode: Int, val mode: Int, val connected: Boolean)

data class LinkStatus(val state: Int, val text: String)

data class DiscoveredServer(val name: String, val host: String, val port: Int, val connected: Boolean)

enum class LinkMode { USB, LAN }

enum class ConnState { IDLE, CONNECTING, CONNECTED, RECONNECTING, ERROR }

data class UiState(val mode: LinkMode = LinkMode.USB, val conn: ConnState = ConnState.IDLE, val address: String = "", val server: ServerInfo? = null, val statusText: String = "未连接", val latest: MeterSample? = null, val history: List<MeterSample> = emptyList(), val discovering: Boolean = false, val discovered: List<DiscoveredServer> = emptyList(), val searched: Boolean = false, val lastSampleAt: Long = 0L, val temperatureC: Double? = null, val pdStatus: PdStatus? = null, val pdEvents: List<PdRecord> = emptyList(), val triggerState: Int = 0, val triggerText: String = "PD 诱骗未启动", val triggerPdos: List<TriggerPdo> = emptyList(), val triggerLogs: List<String> = emptyList(), val lastRequest: PowerRequest? = null, val usbCdc: Boolean = false) {
    val online: Boolean get() = conn == ConnState.CONNECTED && server?.connected == true
    val canTrigger: Boolean get() = online && (mode == LinkMode.LAN || usbCdc)
    fun clearSession() = UiState(mode = mode, discovered = discovered, discovering = discovering, searched = searched)
}

class ProtocolException(message: String) : Exception(message)

object Proto {
    const val HEADER_LEN = 8
    const val MAX_PAYLOAD = 65_000
    const val KIND_HELLO = 0x01
    const val KIND_SET_RATE = 0x02
    const val KIND_PING = 0x03
    const val KIND_TRIGGER_CMD = 0x04
    const val KIND_INFO = 0x81
    const val KIND_SAMPLES = 0x82
    const val KIND_STATUS = 0x83
    const val KIND_PONG = 0x84
    const val KIND_TELEMETRY = 0x85
    const val KIND_PD_STATUS = 0x86
    const val KIND_PD_EVENTS = 0x87
    const val KIND_TRIGGER_STATE = 0x8B
    const val KIND_TRIGGER_PDO = 0x8C
    const val KIND_TRIGGER_LOG = 0x8D
    private const val MAGIC_0 = 0x50
    private const val MAGIC_1 = 0x5A
    private const val VERSION = 1

    class Frame(val kind: Int, val seq: Int, val payload: ByteArray)

    fun readFrame(input: DataInputStream): Frame? {
        val first = input.read()
        if (first < 0) return null
        if (first != MAGIC_0) throw ProtocolException("帧头标识不对")
        val rest = ByteArray(HEADER_LEN - 1)
        input.readFully(rest)
        if ((rest[0].toInt() and 0xFF) != MAGIC_1) throw ProtocolException("帧头标识不对")
        if ((rest[1].toInt() and 0xFF) != VERSION) throw ProtocolException("服务端协议版本不支持")
        val kind = rest[2].toInt() and 0xFF
        val seq = (rest[3].toInt() and 0xFF) or ((rest[4].toInt() and 0xFF) shl 8)
        val length = (rest[5].toInt() and 0xFF) or ((rest[6].toInt() and 0xFF) shl 8)
        if (length > MAX_PAYLOAD) throw ProtocolException("帧内容过大")
        val payload = ByteArray(length)
        input.readFully(payload)
        return Frame(kind, seq, payload)
    }

    fun encode(kind: Int, seq: Int, payload: ByteArray): ByteArray {
        val out = ByteArray(HEADER_LEN + payload.size)
        out[0] = MAGIC_0.toByte()
        out[1] = MAGIC_1.toByte()
        out[2] = VERSION.toByte()
        out[3] = kind.toByte()
        out[4] = (seq and 0xFF).toByte()
        out[5] = ((seq ushr 8) and 0xFF).toByte()
        out[6] = (payload.size and 0xFF).toByte()
        out[7] = ((payload.size ushr 8) and 0xFF).toByte()
        payload.copyInto(out, HEADER_LEN)
        return out
    }

    fun hello(name: String): ByteArray = name.toByteArray(Charsets.UTF_8)

    fun ping(value: Long): ByteArray = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(value).array()

    fun setRate(code: Int): ByteArray = byteArrayOf(code.toByte())

    fun parseInfo(payload: ByteArray): ServerInfo {
        if (payload.size < 4) throw ProtocolException("服务端信息不完整")
        val rate = payload[0].toInt() and 0xFF
        val mode = payload[1].toInt() and 0xFF
        val connected = payload[2].toInt() != 0
        val nameLen = payload[3].toInt() and 0xFF
        var offset = 4
        if (payload.size < offset + nameLen + 1) throw ProtocolException("服务端信息不完整")
        val name = String(payload, offset, nameLen, Charsets.UTF_8)
        offset += nameLen
        val firmwareLen = payload[offset].toInt() and 0xFF
        offset += 1
        if (payload.size < offset + firmwareLen) throw ProtocolException("服务端信息不完整")
        val firmware = String(payload, offset, firmwareLen, Charsets.UTF_8)
        return ServerInfo(name, firmware, rate, mode, connected)
    }

    fun parseStatus(payload: ByteArray): LinkStatus {
        if (payload.isEmpty()) throw ProtocolException("状态内容为空")
        val state = payload[0].toInt() and 0xFF
        val text = String(payload, 1, payload.size - 1, Charsets.UTF_8)
        return LinkStatus(state, text)
    }

    fun parseSamples(payload: ByteArray, now: Long): SampleBatch {
        if (payload.size < 3) throw ProtocolException("采样内容不完整")
        val rate = payload[0].toInt() and 0xFF
        val buffer = ByteBuffer.wrap(payload).order(ByteOrder.LITTLE_ENDIAN)
        buffer.position(1)
        val count = buffer.short.toInt() and 0xFFFF
        if (payload.size != 3 + count * 16) throw ProtocolException("采样数量与长度不一致")
        val samples = ArrayList<MeterSample>(count)
        repeat(count) {
            val tMs = buffer.int.toLong() and 0xFFFF_FFFFL
            val vbusUv = buffer.int
            val ibusUa = buffer.int
            val flags = buffer.short.toInt() and 0xFFFF
            buffer.short
            val vbus = vbusUv / 1_000_000.0
            val ibus = ibusUa / 1_000_000.0
            samples.add(MeterSample(tMs, vbus, ibus, vbus * ibus, (flags and 2) != 0, now))
        }
        return SampleBatch(rate, samples)
    }

    fun parseTelemetry(payload: ByteArray): Telemetry {
        if (payload.size < 7) throw ProtocolException("温度内容不完整")
        val buffer = ByteBuffer.wrap(payload).order(ByteOrder.LITTLE_ENDIAN)
        val tMs = buffer.int.toLong() and 0xFFFF_FFFFL
        val temp = buffer.short / 100.0
        val valid = buffer.get().toInt() != 0
        return Telemetry(tMs, temp, valid)
    }

    fun parsePdStatus(payload: ByteArray): PdStatus {
        if (payload.size < 12) throw ProtocolException("PD 状态内容不完整")
        val buffer = ByteBuffer.wrap(payload).order(ByteOrder.LITTLE_ENDIAN)
        val tMs = buffer.int.toLong() and 0xFFFF_FFFFL
        val vbus = (buffer.short.toInt() and 0xFFFF) / 1000.0
        val ibus = buffer.short / 1000.0
        val cc1 = (buffer.short.toInt() and 0xFFFF) / 1000.0
        val cc2 = (buffer.short.toInt() and 0xFFFF) / 1000.0
        return PdStatus(tMs, vbus, ibus, cc1, cc2)
    }

    fun parsePdEvents(payload: ByteArray): List<PdRecord> {
        if (payload.isEmpty()) throw ProtocolException("PD 事件内容为空")
        val count = payload[0].toInt() and 0xFF
        val records = ArrayList<PdRecord>(count)
        var offset = 1
        repeat(count) {
            if (payload.size < offset + 8) throw ProtocolException("PD 事件内容不完整")
            val buffer = ByteBuffer.wrap(payload, offset, 8).order(ByteOrder.LITTLE_ENDIAN)
            val tMs = buffer.int.toLong() and 0xFFFF_FFFFL
            val kind = buffer.get().toInt() and 0xFF
            val sop = buffer.get().toInt() and 0xFF
            val messageType = buffer.get().toInt() and 0xFF
            val textLength = buffer.get().toInt() and 0xFF
            offset += 8
            if (payload.size < offset + textLength + 1) throw ProtocolException("PD 事件内容不完整")
            val text = String(payload, offset, textLength, Charsets.UTF_8)
            offset += textLength
            val rawLength = payload[offset].toInt() and 0xFF
            offset += 1
            if (payload.size < offset + rawLength) throw ProtocolException("PD 事件内容不完整")
            val rawHex = payload.toHexString(offset, offset + rawLength, HexFormat.UpperCase)
            offset += rawLength
            records.add(PdRecord(tMs, kind, sop, messageType, text, rawHex))
        }
        return records
    }

    fun parseTriggerState(payload: ByteArray): TriggerState {
        if (payload.isEmpty()) throw ProtocolException("诱骗状态为空")
        return TriggerState(payload[0].toInt() and 0xFF, String(payload, 1, payload.size - 1, Charsets.UTF_8))
    }

    fun parseTriggerPdos(payload: ByteArray): List<TriggerPdo> {
        if (payload.isEmpty()) throw ProtocolException("诱骗 PDO 为空")
        val count = payload[0].toInt() and 0xFF
        if (payload.size != 1 + count * 8) throw ProtocolException("诱骗 PDO 长度不对")
        val pdos = ArrayList<TriggerPdo>(count)
        repeat(count) { index ->
            val offset = 1 + index * 8
            pdos.add(
                TriggerPdo(
                    index = payload[offset].toInt() and 0xFF,
                    kind = payload[offset + 1].toInt() and 0xFF,
                    minMv = readU16(payload, offset + 2),
                    maxMv = readU16(payload, offset + 4),
                    maxMa = readU16(payload, offset + 6),
                ),
            )
        }
        return pdos
    }

    fun parseTriggerLog(payload: ByteArray): String = String(payload, Charsets.UTF_8)

    fun triggerEnter(kind: Int, emarker: Int, sink: Int): ByteArray = byteArrayOf(0, kind.toByte(), emarker.toByte(), sink.toByte())

    fun triggerReadPdo(): ByteArray = byteArrayOf(1)

    fun triggerRequest(index: Int, voltageMv: Int, currentMa: Int): ByteArray {
        val voltage = voltageMv.coerceIn(0, 65535)
        val current = currentMa.coerceIn(0, 65535)
        return byteArrayOf(2, index.toByte(), (voltage and 0xFF).toByte(), ((voltage ushr 8) and 0xFF).toByte(), (current and 0xFF).toByte(), ((current ushr 8) and 0xFF).toByte())
    }

    fun triggerClose(): ByteArray = byteArrayOf(3)

    fun triggerRaw(command: String): ByteArray = byteArrayOf(4) + command.toByteArray(Charsets.UTF_8)

    fun triggerConfig(kind: Int, emarker: Int, sink: Int): ByteArray = byteArrayOf(5, kind.toByte(), emarker.toByte(), sink.toByte())

    private fun readU16(payload: ByteArray, offset: Int): Int = (payload[offset].toInt() and 0xFF) or ((payload[offset + 1].toInt() and 0xFF) shl 8)
}
