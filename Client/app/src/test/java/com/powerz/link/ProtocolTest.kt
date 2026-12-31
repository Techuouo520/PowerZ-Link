package com.powerz.link

import com.powerz.link.data.CdcLines
import com.powerz.link.data.CdcPort
import com.powerz.link.data.CdcProtocol
import com.powerz.link.data.CdcState
import com.powerz.link.data.CdcTrigger
import com.powerz.link.data.HidProtocol
import com.powerz.link.data.HidReader
import com.powerz.link.data.PdDetail
import com.powerz.link.data.PdRecord
import com.powerz.link.data.PowerRequest
import com.powerz.link.data.Proto
import com.powerz.link.data.ProtocolException
import com.powerz.link.data.TriggerPdo
import com.powerz.link.data.decodeEmarker
import com.powerz.link.data.decodePdRecord
import com.powerz.link.data.initialRequest
import com.powerz.link.data.isSourceCaps
import com.powerz.link.data.parseSetpoint
import com.powerz.link.data.sourcePdosBefore
import com.powerz.link.data.supportsPps
import java.io.ByteArrayInputStream
import java.io.DataInputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    private val captured = "410180020100000BDE0E00008D02000062120000E2FFFFFFC6120000C8FFFFFF0080557E557E8C05D5015D7E008003200000FF00000000000000000000000000".hexToByteArray()
    private val pps = TriggerPdo(6, 1, 3300, 11000, 3000)

    private class FakeCdcPort(val respond: Boolean = true) : CdcPort {
        val written = mutableListOf<String>()
        val chunks = ArrayDeque<ByteArray>()
        var closed = false
        override fun write(bytes: ByteArray) {
            val line = bytes.decodeToString()
            check(line.endsWith("\r\n"))
            val cmd = line.trim()
            written.add(cmd)
            if (respond && cmd == "entry pd") { chunks.addLast("rea".toByteArray()); chunks.addLast("dy: PD3.0\r\n".toByteArray()) }
            if (cmd == "pd pdo") { chunks.addLast("max power: 65W\r\nFixed: 5.00V 3.00A\nP".toByteArray()); chunks.addLast("PS: 3.30-11.00V 3.00A\r\n".toByteArray()) }
        }
        override fun read(buffer: ByteArray, timeoutMs: Int): Int {
            val bytes = chunks.removeFirstOrNull() ?: return -1
            bytes.copyInto(buffer)
            return bytes.size
        }
        override fun close() { closed = true }
    }

    @Test
    fun frameRoundTrip() {
        val bytes = Proto.encode(Proto.KIND_PING, 7, Proto.ping(42))
        val frame = Proto.readFrame(DataInputStream(ByteArrayInputStream(bytes)))
        assertNotNull(frame)
        assertEquals(Proto.KIND_PING, frame!!.kind)
        assertEquals(7, frame.seq)
        assertEquals(42L, ByteBuffer.wrap(frame.payload).order(ByteOrder.LITTLE_ENDIAN).long)
    }

    @Test
    fun infoParse() {
        val name = "桌面机".toByteArray(Charsets.UTF_8)
        val firmware = "KM003C 1.9.9".toByteArray(Charsets.UTF_8)
        val payload = ByteArray(5 + name.size + firmware.size)
        payload[0] = 2; payload[1] = 0; payload[2] = 1; payload[3] = name.size.toByte()
        name.copyInto(payload, 4)
        payload[4 + name.size] = firmware.size.toByte()
        firmware.copyInto(payload, 5 + name.size)
        val info = Proto.parseInfo(payload)
        assertEquals("桌面机", info.name)
        assertEquals("KM003C 1.9.9", info.firmware)
        assertEquals(2, info.rateCode)
        assertTrue(info.connected)
    }

    @Test
    fun samplesParse() {
        val buffer = ByteBuffer.allocate(3 + 32).order(ByteOrder.LITTLE_ENDIAN)
        buffer.put(2).putShort(2)
        buffer.putInt(100).putInt(5_000_000).putInt(1_234_000).putShort(1).putShort(0)
        buffer.putInt(120).putInt(-4_900_000).putInt(-2_000_000).putShort(3).putShort(0)
        val batch = Proto.parseSamples(buffer.array(), 1000L)
        assertEquals(2, batch.rateCode)
        assertEquals(2, batch.samples.size)
        assertEquals(5.0, batch.samples[0].vbusV, 0.0001)
        assertEquals(1.234, batch.samples[0].ibusA, 0.0001)
        assertEquals(6.17, batch.samples[0].powerW, 0.01)
        assertEquals(-4.9, batch.samples[1].vbusV, 0.0001)
        assertEquals(-2.0, batch.samples[1].ibusA, 0.0001)
        assertEquals(true, batch.samples[1].hid)
    }

    @Test(expected = ProtocolException::class)
    fun rejectsWrongLength() {
        val payload = ByteBuffer.allocate(3 + 16).order(ByteOrder.LITTLE_ENDIAN).put(0).putShort(2).array()
        Proto.parseSamples(payload, 0L)
    }

    @Test(expected = ProtocolException::class)
    fun rejectsBadMagic() {
        val bytes = Proto.encode(Proto.KIND_PING, 1, Proto.ping(1))
        bytes[0] = 'X'.code.toByte()
        Proto.readFrame(DataInputStream(ByteArrayInputStream(bytes)))
    }

    @Test
    fun telemetryParse() {
        val payload = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(123).putShort(3140).put(1).put(0).array()
        val telemetry = Proto.parseTelemetry(payload)
        assertEquals(123L, telemetry.tMs)
        assertEquals(31.4, telemetry.tempC, 0.001)
        assertTrue(telemetry.valid)
    }

    @Test
    fun pdStatusParse() {
        val payload = ByteBuffer.allocate(14).order(ByteOrder.LITTLE_ENDIAN).putInt(9).putShort(5000).putShort((-1200).toShort()).putShort(3300).putShort(0).putShort(0).array()
        val status = Proto.parsePdStatus(payload)
        assertEquals(5.0, status.vbusV, 0.001)
        assertEquals(-1.2, status.ibusA, 0.001)
        assertEquals(3.3, status.cc1V, 0.001)
    }

    @Test
    fun pdEventsParse() {
        val text = "Source_Capabilities: 5.0V/3.00A".toByteArray()
        val raw = byteArrayOf(0xA1.toByte(), 0x11, 0x2C, 0x91.toByte(), 0x01, 0x00)
        val buffer = ByteBuffer.allocate(1 + 8 + text.size + 1 + raw.size).order(ByteOrder.LITTLE_ENDIAN)
        buffer.put(1).putInt(100).put(2).put(1).put(1).put(text.size.toByte()).put(text).put(raw.size.toByte()).put(raw)
        val records = Proto.parsePdEvents(buffer.array())
        assertEquals(1, records.size)
        assertEquals(2, records[0].kind)
        assertEquals(1, records[0].sop)
        assertTrue(records[0].text.contains("Source_Capabilities"))
        assertEquals("A1112C910100", records[0].rawHex)
    }

    @Test
    fun triggerStateParse() {
        val state = Proto.parseTriggerState(byteArrayOf(2) + "PD 诱骗已就绪".toByteArray())
        assertEquals(2, state.state)
        assertEquals("PD 诱骗已就绪", state.text)
    }

    @Test
    fun triggerPdosParse() {
        val payload = ByteBuffer.allocate(1 + 16).order(ByteOrder.LITTLE_ENDIAN).put(2).put(1).put(0).putShort(5000).putShort(5000).putShort(3000).put(2).put(1).putShort(5000).putShort(20000).putShort(3250).array()
        val pdos = Proto.parseTriggerPdos(payload)
        assertEquals(2, pdos.size)
        assertEquals(5000, pdos[0].minMv)
        assertEquals(20000, pdos[1].maxMv)
        assertEquals(3250, pdos[1].maxMa)
    }

    @Test
    fun triggerRequestEncoding() {
        val bytes = Proto.triggerRequest(5, 12000, 3000)
        assertEquals(6, bytes.size)
        assertEquals(2, bytes[0].toInt())
        assertEquals(5, bytes[1].toInt())
        assertEquals(12000, (bytes[2].toInt() and 0xFF) or ((bytes[3].toInt() and 0xFF) shl 8))
        assertEquals(3000, (bytes[4].toInt() and 0xFF) or ((bytes[5].toInt() and 0xFF) shl 8))
    }

    @Test
    fun hidQueryIsPaddedAndReusesDirectBuffer() {
        val buffer = ByteBuffer.allocateDirect(64)
        repeat(64) { buffer.put(0x7F) }
        HidProtocol.request(buffer, 256, HidProtocol.ADC)
        val bytes = ByteArray(64)
        buffer.get(bytes)
        assertArrayEquals(byteArrayOf(12, 0, 2, 0).copyOf(64), bytes)
        HidProtocol.request(buffer, 255, HidProtocol.PD)
        buffer.get(bytes)
        assertArrayEquals(byteArrayOf(12, -1, 32, 0).copyOf(64), bytes)
    }

    @Test
    fun hidReaderSkipsOutdatedRepliesAndWrapsSequence() {
        val frame = captured.clone()
        val request = ByteArray(64)
        var outdated = true
        var received = 0
        val reader = HidReader({ it.get(request) }, {
            val seq = request[1].toInt() and 0xFF
            assertEquals(received and 0xFF, seq)
            frame[1] = if (outdated) (seq - 1).toByte() else request[1]
            it.put(frame)
            if (!outdated) received++
            outdated = false
        })
        repeat(260) { reader.adc(it.toLong(), 0L) }
        assertEquals(260, received)
    }

    @Test
    fun hidReaderRejectsIncompleteTransfersAndStaleReplies() {
        val truncated = HidReader({ it.position(3) }, { it.put(captured) })
        assertThrows(IOException::class.java) { truncated.adc(0, 0) }
        val stale = HidReader({ it.position(64) }, { it.put(captured) })
        assertThrows(IOException::class.java) { stale.adc(0, 0) }
    }

    @Test
    fun readsRealKm003cReportAndFiltersInvalidTemperature() {
        val report = ByteBuffer.allocateDirect(64).put(captured).apply { flip() }
        val payload = requireNotNull(HidProtocol.response(report, 1, HidProtocol.ADC))
        assertEquals(44, payload.remaining())
        val reading = requireNotNull(HidProtocol.adc(payload, 50, 100))
        assertEquals(0.003806, reading.sample.vbusV, 1e-9)
        assertEquals(0.000653, reading.sample.ibusA, 1e-9)
        assertEquals(0.003806 * 0.000653, reading.sample.powerW, 1e-12)
        assertEquals(3.2341, reading.lines.cc1V, 0.00001)
        assertEquals(3.2341, reading.lines.cc2V, 0.00001)
        assertEquals(0.142, reading.lines.dpV)
        assertEquals(0.0469, reading.lines.dmV)
        assertNull(reading.temperatureC)
        assertEquals(50L, reading.sample.tMs)
        assertEquals(100L, reading.sample.at)
        assertTrue(reading.sample.hid)
    }

    @Test
    fun decodesOlderReportReverseCurrentAndUnsignedVoltages() {
        val report = ByteBuffer.wrap(captured.clone()).order(ByteOrder.LITTLE_ENDIAN)
        report.putInt(4, (40 shl 22) or 1).putInt(8, 20_000_000).putInt(12, -1_150_000).putShort(32, 4160).putShort(36, 50000.toShort())
        val payload = requireNotNull(HidProtocol.response(report.apply { limit(48) }, 1, HidProtocol.ADC))
        val reading = requireNotNull(HidProtocol.adc(payload, 0L, 10L))
        assertEquals(-23.0, reading.sample.powerW, 1e-8)
        assertEquals(32.5, reading.temperatureC)
        assertEquals(5.0, reading.lines.cc2V, 1e-8)
    }

    @Test
    fun rejectsWrongAttributeSequenceTypeAndTruncatedFrames() {
        val report = ByteBuffer.wrap(captured.clone())
        assertNull(HidProtocol.response(report, 2, HidProtocol.ADC))
        assertNull(HidProtocol.response(report, 1, HidProtocol.PD))
        for (n in 0 until 52) assertNull(HidProtocol.response(report.apply { limit(n) }, 1, HidProtocol.ADC))
        report.apply { clear() }.put(0, 5)
        assertNull(HidProtocol.response(report, 1, HidProtocol.ADC))
        assertNull(HidProtocol.adc(ByteBuffer.allocate(39), 0, 0))
    }

    @Test
    fun pdPreambleAloneDoesNotCreateMessages() {
        val report = ByteBuffer.wrap("41068000100000037554050004000000A30CA30C".hexToByteArray())
        val payload = requireNotNull(HidProtocol.response(report, 6, HidProtocol.PD))
        assertTrue(HidProtocol.events(payload).isEmpty())
    }

    @Test
    fun parsesHidPdEventsAndSkipsIncompleteTail() {
        val body = "4501020300210B0400000000A1112C91010007060000000081004508000000220C000000000001".hexToByteArray()
        val records = HidProtocol.events(ByteBuffer.wrap(ByteArray(12) + body))
        assertEquals(listOf(0, 2, 2, 1), records.map { it.kind })
        assertEquals(0x030201L, records.first().tMs)
        assertEquals("源端能力", decodePdRecord(records[1]).title)
        assertEquals("GoodCRC", decodePdRecord(records[2]).english)
    }

    @Test
    fun decodesSourceCapabilities() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 0, messageType = 1, text = "Data(SourceCapabilities): 5.0V/3.00A", rawHex = "A1112C910100", at = 1000)
        val detail = decodePdRecord(record)
        assertEquals("源端能力", detail.title)
        assertEquals("源端 → 受端", detail.direction)
        assertEquals(1, detail.header?.numObjects)
        assertEquals(1, detail.objects.size)
        assertTrue(detail.objects[0].detail.contains("5.00 V") && detail.objects[0].detail.contains("3.00 A"))
        assertTrue(detail.binaryContains("0001 0001 1010 0001"))
    }

    @Test
    fun decodesGoodCrcAsConfirmation() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 0, messageType = 1, text = "Control(GoodCRC)", rawHex = "A101", at = 1000)
        val detail = decodePdRecord(record)
        assertEquals("确认收到", detail.title)
        assertEquals("源端确认", detail.direction)
        assertEquals(0, detail.header?.numObjects)
    }

    @Test
    fun decodesRequest() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 0, messageType = 2, text = "Data(Request): 3.00A", rawHex = "A2112CB10410", at = 1000)
        val detail = decodePdRecord(record)
        assertEquals("电压电流请求", detail.title)
        assertEquals(1, detail.objects.size)
        assertTrue(detail.objects[0].detail.contains("位置 1") && detail.objects[0].detail.contains("3.00 A"))
    }

    @Test
    fun decodesEmarker() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 1, messageType = 15, text = "Data(VendorDefined)", rawHex = "8F5141A000FF012B0018000000004369544040460A00", at = 1000)
        val info = requireNotNull(decodeEmarker(record))
        assertEquals(0x2B01, info.vendorId)
        assertEquals(0x4054, info.productId)
        assertEquals(0x6943, info.bcdDevice)
        assertEquals("被动线缆", info.productType)
        assertEquals("USB 2.0", info.speed)
        assertEquals(5.0, info.currentAmps, 0.001)
        assertEquals(50, info.maxVoltageVolts)
        assertEquals(250, info.maxWatts)
    }

    @Test
    fun decodesPpsRequestWithCaps() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 0, messageType = 2, text = "Data(Request)", rawHex = "A2113C840360", at = 1000)
        val caps = List(5) { 0x0001912C } + 0xC0DC213C.toInt()
        val detail = decodePdRecord(record, caps).objects[0].detail
        assertTrue(detail.contains("PDO 位置 6") && detail.contains("PPS 输出 9.00 V / 工作 3.00 A"))
    }

    @Test
    fun decodesVdmHeader() {
        val record = PdRecord(tMs = 10, kind = 2, sop = 1, messageType = 15, text = "Data(VendorDefined)", rawHex = "8F5141A000FF012B0018000000004369544040460A00", at = 1000)
        val detail = decodePdRecord(record)
        assertEquals("Discover Identity ACK · PD SID", detail.summary)
        assertTrue(detail.objects[1].detail.contains("被动线缆"))
    }

    @Test
    fun goodCrcDoesNotReplaceSourceCapsOrCrossDisconnects() {
        val caps = PdRecord(1, 2, 0, 1, "", "A1112C910100")
        val ack = PdRecord(2, 2, 0, 1, "", "A101")
        val request = PdRecord(3, 2, 0, 2, "", "82102CB10410")
        assertTrue(isSourceCaps(caps) && !isSourceCaps(ack))
        val pdos = sourcePdosBefore(listOf(caps, ack, request), request)
        assertEquals("PDO 1 · 5.00 V / 3.00 A", decodePdRecord(request, pdos).objects.single().brief)
        assertTrue(sourcePdosBefore(listOf(caps, PdRecord(2, 1, 0, 0, "", ""), request), request).isEmpty())
    }

    @Test
    fun cdcEmitsOneCommandPerLineAndValidatesLimits() {
        assertNull(CdcProtocol.config(byteArrayOf(0, 4, 1, 1)))
        assertNull(CdcProtocol.config(byteArrayOf(0)))
        assertEquals("pdm set type=3,em=1,sink=0", CdcProtocol.config(Proto.triggerEnter(3, 1, 0)))
        assertEquals(TriggerPdo(1, 0, 5000, 5000, 3000), CdcProtocol.parsePdo("Fixed:     5.00V 3.00A", 1))
        assertEquals(TriggerPdo(7, 1, 3300, 21000, 5000), CdcProtocol.parsePdo("PPS: 3.30-21.00V 5.00A", 7))
        assertNull(CdcProtocol.parsePdo("PPS: 21.00-3.30V 5.0A", 1))
        assertThrows(IOException::class.java) { CdcProtocol.line("pd pdo\r\npdm close") }
        assertThrows(IOException::class.java) { CdcLines().consume(ByteArray(2049) { 65 }, 2049) {} }
    }

    @Test
    fun cdcReadsFragmentedPdosThenOnlyAppliesExplicitRequests() = runBlocking {
        val port = FakeCdcPort()
        var state = CdcState()
        val warnings = mutableListOf<String>()
        val controller = CdcTrigger(this, { port }, { state = it }, {}, warnings::add, spacingMs = 0)
        assertFalse(controller.submit(Proto.triggerReadPdo()))
        assertTrue(controller.submit(Proto.triggerEnter(0, 0, 0)))
        assertFalse(controller.submit(Proto.triggerEnter(0, 0, 0)))
        withTimeout(2000) { while (state.pdos.size != 2) delay(5) }
        assertEquals(listOf("pdm open", "pdm set type=0,em=0,sink=0", "entry pd", "pd pdo"), port.written)
        assertEquals(2, state.state)
        controller.submit(Proto.triggerRequest(2, 11020, 1000))
        controller.submit(Proto.triggerRequest(2, 9020, 2950))
        withTimeout(2000) { while (state.sent == null) delay(5) }
        assertEquals(1, warnings.size)
        assertEquals(PowerRequest(2, 9020, 2950), state.sent)
        assertEquals(listOf("pd req=2,volt=9020,cur=2950"), port.written.filter { it.startsWith("pd req") })
        controller.submit(Proto.triggerRequest(1, 0, 0))
        withTimeout(2000) { while (state.sent?.index != 1) delay(5) }
        assertEquals("pd req=1", port.written.last())
        controller.submit(Proto.triggerReadPdo())
        withTimeout(2000) { while (state.sent != null || state.pdos.size != 2) delay(5) }
        controller.submit(Proto.triggerClose())
        withTimeout(2000) { while (!port.closed) delay(5) }
        assertEquals("pdm close", port.written.last())
        assertEquals(CdcState(), state)
    }

    @Test
    fun cdcTimesOutWithoutReadyAndNeverRequestsPower() = runBlocking {
        val port = FakeCdcPort(false)
        var state = CdcState()
        val controller = CdcTrigger(this, { port }, { state = it }, {}, {}, spacingMs = 0, readyTimeoutMs = 35)
        controller.submit(Proto.triggerEnter(1, 1, 1))
        withTimeout(2000) { while (!port.closed) delay(5) }
        assertFalse(port.written.any { it.startsWith("pd req") || it == "pd pdo" })
        assertEquals("pdm close", port.written.last())
        assertEquals(3, state.state)
    }

    @Test
    fun cdcDisconnectDuringStartupCancelsQueuedCommands() = runBlocking {
        val port = FakeCdcPort()
        val controller = CdcTrigger(this, { port }, {}, {}, {})
        controller.submit(Proto.triggerEnter(1, 0, 0))
        withTimeout(1000) { while (port.written.isEmpty()) delay(5) }
        controller.submit(Proto.triggerRequest(2, 9000, 3000))
        controller.stop()
        withTimeout(1000) { while (!port.closed) delay(5) }
        assertEquals(listOf("pdm open", "pdm close"), port.written)
    }

    @Test
    fun setpointInputHasNoFloatingPointRoundingOrSilentClamps() {
        assertEquals(8860, parseSetpoint("8.86", 3300, 11000, 20))
        assertEquals(3000, parseSetpoint("3,00", 50, 3000, 50))
        assertEquals(50, parseSetpoint(".05", 50, 3000, 50))
        for (invalid in listOf("8.85", "0", "12.05", "9.0001", "9E0", ".", "NaN", "-2", "9.8.1")) assertNull(parseSetpoint(invalid, 3300, 11000, 20))
    }

    @Test
    fun ppsSelectionAndRequestMustUseSameActivePdo() {
        val previous = PowerRequest(6, 9060, 2850)
        assertEquals(previous, pps.initialRequest(previous))
        assertEquals(previous, PowerRequest.decode(previous.payload()))
        assertEquals(PowerRequest(7, 5000, 5000), pps.copy(index = 7, maxMa = 5000).initialRequest(previous))
        assertFalse(previous.copy(index = 7).validFor(pps))
        assertFalse(previous.copy(mv = 9090).validFor(pps))
        assertFalse(previous.copy(ma = 2890).validFor(pps))
        assertFalse(previous.copy(ma = 0).validFor(pps))
        assertFalse(previous.copy(ma = 3050).validFor(pps))
        assertFalse(previous.copy(mv = 11020).validFor(pps))
        assertFalse(previous.copy(mv = 3280).validFor(pps))
        assertFalse(PowerRequest(6, 0, 0).validFor(pps))
        assertFalse(pps.copy(maxMv = 3200).supportsPps)
        assertFalse(pps.copy(maxMa = 0).supportsPps)
        assertNull(PowerRequest.decode(byteArrayOf(2, 1)))
        assertEquals(PowerRequest(6, 5100, 2950), pps.copy(minMv = 5081, maxMa = 2999).initialRequest(null))
    }

    private fun PdDetail.binaryContains(text: String): Boolean = header?.binary?.contains(text) == true
}
