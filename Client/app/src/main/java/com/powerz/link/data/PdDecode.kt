package com.powerz.link.data

import java.util.Locale

data class PdHeaderInfo(
    val raw: Int,
    val messageType: Int,
    val dataRole: Int,
    val specRevision: Int,
    val powerRole: Int,
    val messageId: Int,
    val numObjects: Int,
    val extended: Boolean,
    val hex: String,
    val binary: String,
)

data class PdObjectInfo(val index: Int, val raw: Int, val hex: String, val binary: String, val detail: String, val brief: String = detail)

enum class PdFlow { SOURCE, SINK, SOURCE_CONFIRM, SINK_CONFIRM, CABLE, CONNECT, DISCONNECT, ERROR, CHUNK, UNKNOWN }

enum class PdCategory { CONTROL, DATA, EXTENDED, EVENT, ERROR }

data class PdDetail(
    val kind: Int,
    val title: String,
    val english: String,
    val direction: String,
    val flow: PdFlow,
    val category: PdCategory,
    val sopShort: String,
    val time: Long,
    val header: PdHeaderInfo?,
    val objects: List<PdObjectInfo>,
    val rawHex: String,
    val summary: String,
)

fun sourcePdosBefore(events: List<PdRecord>, record: PdRecord): List<Int> {
    val end = events.indexOf(record).takeIf { it >= 0 } ?: events.size
    val caps = (end - 1 downTo 0).asSequence().map { events[it] }.takeWhile { it.kind !in 0..1 }.firstOrNull(::isSourceCaps) ?: return emptyList()
    val raw = hexToBytes(caps.rawHex)
    val header = parseHeader(raw) ?: return emptyList()
    val count = header.numObjects.coerceAtMost(((raw.size - 2) / 4).coerceAtLeast(0))
    return (0 until count).map { le32(raw, 2 + it * 4) }
}

fun isSourceCaps(record: PdRecord): Boolean {
    if (record.kind != 2 || record.sop != 0 || record.messageType != 1) return false
    val header = parseHeader(hexToBytes(record.rawHex)) ?: return false
    return !header.extended && header.numObjects > 0 && header.messageType == 0x01
}

fun decodePdRecord(record: PdRecord, caps: List<Int> = emptyList()): PdDetail {
    val raw = hexToBytes(record.rawHex)
    val header = if (record.kind in 2..4) parseHeader(raw) else null
    val type = header?.let { pdTypeInfo(it) } ?: TypeInfo("PD 事件", "PD Event")
    val kindTitle = when (record.kind) {
        0 -> "PD 连接"
        1 -> "PD 断开"
        3 -> "解析错误"
        4 -> "分块消息"
        else -> type.title
    }
    val kindEnglish = when (record.kind) {
        0 -> "Connect"
        1 -> "Disconnect"
        3 -> "Decode error"
        4 -> "Chunked message"
        else -> type.english
    }
    val objects = if (record.kind == 2 && header != null) decodeObjects(raw, header, caps, record.sop >= 1) else emptyList()
    val vdm = if (record.kind == 2 && header != null && !header.extended && header.numObjects > 0 && header.messageType == 0x0F && raw.size >= 6) vdmShort(le32(raw, 2)) else null
    val flow = flow(record, header)
    val category = when {
        record.kind == 3 -> PdCategory.ERROR
        record.kind != 2 -> PdCategory.EVENT
        header?.extended == true -> PdCategory.EXTENDED
        header?.numObjects == 0 -> PdCategory.CONTROL
        else -> PdCategory.DATA
    }
    return PdDetail(
        kind = record.kind,
        title = kindTitle,
        english = kindEnglish,
        direction = flowLabel(flow),
        flow = flow,
        category = category,
        sopShort = sopShort(record.sop),
        time = record.at,
        header = header,
        objects = objects,
        rawHex = spacedHex(raw),
        summary = summaryBody(record.text).ifBlank { vdm ?: "" },
    )
}

private data class TypeInfo(val title: String, val english: String)

private fun parseHeader(raw: ByteArray): PdHeaderInfo? {
    if (raw.size < 2) return null
    val value = (raw[0].toInt() and 0xFF) or ((raw[1].toInt() and 0xFF) shl 8)
    return PdHeaderInfo(
        raw = value,
        messageType = value and 0x1F,
        dataRole = (value ushr 5) and 1,
        specRevision = (value ushr 6) and 3,
        powerRole = (value ushr 8) and 1,
        messageId = (value ushr 9) and 7,
        numObjects = (value ushr 12) and 7,
        extended = ((value ushr 15) and 1) == 1,
        hex = hex16(value),
        binary = binary16(value),
    )
}

private fun pdTypeInfo(header: PdHeaderInfo): TypeInfo {
    return when {
        header.extended -> extendedType(header.messageType)
        header.numObjects == 0 -> controlType(header.messageType)
        else -> dataType(header.messageType)
    }
}

private fun controlType(type: Int): TypeInfo = when (type) {
    0x01 -> TypeInfo("确认收到", "GoodCRC")
    0x02 -> TypeInfo("降到最低", "GotoMin")
    0x03 -> TypeInfo("接受请求", "Accept")
    0x04 -> TypeInfo("拒绝请求", "Reject")
    0x05 -> TypeInfo("保活", "Ping")
    0x06 -> TypeInfo("电源就绪", "PS_RDY")
    0x07 -> TypeInfo("请求源能力", "Get_Source_Cap")
    0x08 -> TypeInfo("请求受能力", "Get_Sink_Cap")
    0x09 -> TypeInfo("数据角色切换", "DR_Swap")
    0x0A -> TypeInfo("电源角色切换", "PR_Swap")
    0x0B -> TypeInfo("VCONN 切换", "VCONN_Swap")
    0x0C -> TypeInfo("等待", "Wait")
    0x0D -> TypeInfo("软复位", "Soft_Reset")
    0x0E -> TypeInfo("数据复位", "Data_Reset")
    0x0F -> TypeInfo("数据复位完成", "Data_Reset_Complete")
    0x10 -> TypeInfo("不支持", "Not_Supported")
    0x11 -> TypeInfo("请求扩展源能力", "Get_Source_Cap_Extended")
    0x12 -> TypeInfo("请求状态", "Get_Status")
    0x13 -> TypeInfo("快速角色切换", "FR_Swap")
    0x14 -> TypeInfo("请求 PPS 状态", "Get_PPS_Status")
    0x15 -> TypeInfo("请求国家代码", "Get_Country_Codes")
    0x16 -> TypeInfo("请求扩展受能力", "Get_Sink_Cap_Extended")
    0x17 -> TypeInfo("请求源信息", "Get_Source_Info")
    0x18 -> TypeInfo("请求版本", "Get_Revision")
    else -> TypeInfo("控制报文 0x%02X".format(Locale.US, type), "Control 0x%02X".format(Locale.US, type))
}

private fun dataType(type: Int): TypeInfo = when (type) {
    0x01 -> TypeInfo("源端能力", "Source_Capabilities")
    0x02 -> TypeInfo("电压电流请求", "Request")
    0x03 -> TypeInfo("内置自检", "BIST")
    0x04 -> TypeInfo("受端能力", "Sink_Capabilities")
    0x05 -> TypeInfo("电池状态", "Battery_Status")
    0x06 -> TypeInfo("告警", "Alert")
    0x07 -> TypeInfo("请求国家信息", "Get_Country_Info")
    0x08 -> TypeInfo("进入 USB", "Enter_USB")
    0x09 -> TypeInfo("EPR 请求", "EPR_Request")
    0x0A -> TypeInfo("EPR 模式", "EPR_Mode")
    0x0B -> TypeInfo("源端信息", "Source_Info")
    0x0C -> TypeInfo("版本", "Revision")
    0x0F -> TypeInfo("厂商自定义", "Vendor_Defined")
    else -> TypeInfo("数据报文 0x%02X".format(Locale.US, type), "Data 0x%02X".format(Locale.US, type))
}

private fun extendedType(type: Int): TypeInfo = when (type) {
    0x01 -> TypeInfo("扩展源端能力", "Source_Capabilities_Extended")
    0x02 -> TypeInfo("状态", "Status")
    0x03 -> TypeInfo("请求电池能力", "Get_Battery_Cap")
    0x04 -> TypeInfo("请求电池状态", "Get_Battery_Status")
    0x05 -> TypeInfo("电池能力", "Battery_Capabilities")
    0x06 -> TypeInfo("请求厂商信息", "Get_Manufacturer_Info")
    0x07 -> TypeInfo("厂商信息", "Manufacturer_Info")
    0x08 -> TypeInfo("安全请求", "Security_Request")
    0x09 -> TypeInfo("安全响应", "Security_Response")
    0x0A -> TypeInfo("固件更新请求", "Firmware_Update_Request")
    0x0B -> TypeInfo("固件更新响应", "Firmware_Update_Response")
    0x0C -> TypeInfo("PPS 状态", "PPS_Status")
    0x0D -> TypeInfo("国家信息", "Country_Info")
    0x0E -> TypeInfo("国家代码", "Country_Codes")
    0x0F -> TypeInfo("扩展受端能力", "Sink_Capabilities_Extended")
    0x10 -> TypeInfo("扩展控制", "Extended_Control")
    0x11 -> TypeInfo("EPR 源端能力", "EPR_Source_Capabilities")
    0x12 -> TypeInfo("EPR 受端能力", "EPR_Sink_Capabilities")
    0x1E -> TypeInfo("厂商扩展", "Vendor_Defined_Extended")
    else -> TypeInfo("扩展报文 0x%02X".format(Locale.US, type), "Extended 0x%02X".format(Locale.US, type))
}

private fun flow(record: PdRecord, header: PdHeaderInfo?): PdFlow {
    if (record.kind == 0) return PdFlow.CONNECT
    if (record.kind == 1) return PdFlow.DISCONNECT
    if (record.kind == 3) return PdFlow.ERROR
    if (record.kind == 4) return PdFlow.CHUNK
    if (header == null) return PdFlow.UNKNOWN
    if (record.sop >= 1) return PdFlow.CABLE
    if (!header.extended && header.numObjects == 0 && header.messageType == 1) {
        return if (header.powerRole == 1) PdFlow.SOURCE_CONFIRM else PdFlow.SINK_CONFIRM
    }
    return if (header.powerRole == 1) PdFlow.SOURCE else PdFlow.SINK
}

private fun flowLabel(flow: PdFlow): String = when (flow) {
    PdFlow.SOURCE -> "源端 → 受端"
    PdFlow.SINK -> "受端 → 源端"
    PdFlow.SOURCE_CONFIRM -> "源端确认"
    PdFlow.SINK_CONFIRM -> "受端确认"
    PdFlow.CABLE -> "线缆"
    PdFlow.CONNECT -> "连接"
    PdFlow.DISCONNECT -> "断开"
    PdFlow.ERROR -> "错误"
    PdFlow.CHUNK -> "分块"
    PdFlow.UNKNOWN -> "方向未知"
}

private fun sopShort(sop: Int): String = when (sop) {
    0 -> "SOP"
    1 -> "SOP'"
    2 -> "SOP''"
    3 -> "SOP'_Debug"
    4 -> "SOP''_Debug"
    else -> "SOP $sop"
}

private fun decodeObjects(raw: ByteArray, header: PdHeaderInfo, caps: List<Int>, cable: Boolean): List<PdObjectInfo> {
    if (header.extended) {
        val payload = if (raw.size > 4) raw.copyOfRange(4, raw.size) else ByteArray(0)
        return payload.toList().chunked(4).mapIndexed { index, bytes ->
            val value = bytes.toIntLe()
            PdObjectInfo(index + 1, value, hex32(value), binary32(value), "扩展载荷")
        }
    }
    val count = header.numObjects.coerceAtMost(((raw.size - 2) / 4).coerceAtLeast(0))
    val first = if (count > 0) le32(raw, 2) else 0
    return (0 until count).map { index ->
        val value = le32(raw, 2 + index * 4)
        val detail = objectDetail(value, index, header.messageType, first, caps, cable)
        val brief = when (header.messageType) {
            0x01, 0x04 -> detail.substringBefore(" · ")
            0x02, 0x09 -> if (index == 0) requestBrief(value, caps) else decodePdo(value, false, true)
            0x0F -> if (index == 0) vdmShort(value) else detail.substringAfter(" · ", detail)
            else -> hex32(value)
        }
        PdObjectInfo(index + 1, value, hex32(value), binary32(value), detail, brief)
    }
}

private fun objectDetail(value: Int, index: Int, messageType: Int, first: Int, caps: List<Int>, cable: Boolean): String = when (messageType) {
    0x01, 0x04 -> decodePdo(value, index == 0, messageType == 0x01)
    0x02, 0x09 -> if (index == 0) decodeRequest(value, caps) else "PDO 副本 · ${decodePdo(value, false, true)}"
    0x0F -> decodeVdo(value, index, first, cable)
    else -> "数据对象"
}

private fun decodePdo(value: Int, first: Boolean, source: Boolean): String {
    val kind = (value ushr 30) and 0x3
    return when (kind) {
        0 -> {
            val voltage = ((value ushr 10) and 0x3FF) * 0.05
            val current = (value and 0x3FF) * 0.01
            val base = "固定档 %.2f V / %.2f A".format(Locale.US, voltage, current)
            if (!first) return base
            val flags = ArrayList<String>()
            if ((value ushr 29) and 1 == 1) flags.add("Dual-Role Power")
            if (source && (value ushr 28) and 1 == 1) flags.add("USB Suspend")
            if (!source && (value ushr 28) and 1 == 1) flags.add("Higher Capability")
            if ((value ushr 27) and 1 == 1) flags.add("Unconstrained Power")
            if ((value ushr 26) and 1 == 1) flags.add("USB Communications")
            if ((value ushr 25) and 1 == 1) flags.add("Dual-Role Data")
            if (source && (value ushr 24) and 1 == 1) flags.add("Unchunked Extended")
            if (source && (value ushr 23) and 1 == 1) flags.add("EPR Capable")
            val peak = (value ushr 20) and 0x3
            if (source && peak != 0) flags.add("Peak Current $peak")
            if (flags.isEmpty()) base else "$base · ${flags.joinToString(" · ")}"
        }
        1 -> {
            val min = ((value ushr 10) and 0x3FF) * 0.05
            val max = ((value ushr 20) and 0x3FF) * 0.05
            val power = (value and 0x3FF) * 0.25
            "电池 %.2f–%.2f V / %.2f W".format(Locale.US, min, max, power)
        }
        2 -> {
            val min = ((value ushr 10) and 0x3FF) * 0.05
            val max = ((value ushr 20) and 0x3FF) * 0.05
            val current = (value and 0x3FF) * 0.01
            "可变 %.2f–%.2f V / %.2f A".format(Locale.US, min, max, current)
        }
        else -> when ((value ushr 28) and 0x3) {
            0 -> {
                val min = ((value ushr 8) and 0xFF) * 0.1
                val max = ((value ushr 17) and 0xFF) * 0.1
                val current = (value and 0x7F) * 0.05
                val limited = if ((value ushr 27) and 1 == 1) " · Power Limited" else ""
                "PPS %.2f–%.2f V / %.2f A%s".format(Locale.US, min, max, current, limited)
            }
            1 -> {
                val min = ((value ushr 8) and 0xFF) * 0.1
                val max = ((value ushr 17) and 0x1FF) * 0.1
                val power = value and 0xFF
                "EPR AVS %.2f–%.2f V / %d W".format(Locale.US, min, max, power)
            }
            2 -> "SPR AVS"
            else -> "保留的 APDO 类型"
        }
    }
}

private fun requestBrief(value: Int, caps: List<Int>): String {
    val position = (value ushr 28) and 0xF
    val pdo = caps.getOrNull(position - 1) ?: return "PDO $position · 档位未知"
    val working = (value ushr 10) and 0x3FF
    val body = when {
        pdo ushr 30 == 0 -> "%.2f V / %.2f A".format(Locale.US, ((pdo ushr 10) and 0x3FF) * 0.05, working * 0.01)
        pdo ushr 30 == 1 -> "%.2f W".format(Locale.US, working * 0.25)
        pdo ushr 30 == 2 -> "%.2f A".format(Locale.US, working * 0.01)
        pdo ushr 28 == 12 -> "PPS %.2f V / %.2f A".format(Locale.US, ((value ushr 9) and 0xFFF) * 0.02, (value and 0x7F) * 0.05)
        pdo ushr 28 == 13 -> "AVS %.2f V / %.2f A".format(Locale.US, ((value ushr 9) and 0xFFF) * 0.025, (value and 0x7F) * 0.05)
        else -> hex32(value)
    }
    return "PDO $position · $body"
}

private fun decodeRequest(value: Int, caps: List<Int>): String {
    val position = (value ushr 28) and 0xF
    val pdo = caps.getOrNull(position - 1)
    val flags = ArrayList<String>()
    if ((value ushr 27) and 1 == 1) flags.add("Give Back")
    if ((value ushr 26) and 1 == 1) flags.add("Capability Mismatch")
    if ((value ushr 25) and 1 == 1) flags.add("USB Communications")
    if ((value ushr 24) and 1 == 1) flags.add("No USB Suspend")
    if ((value ushr 23) and 1 == 1) flags.add("Unchunked Extended")
    if ((value ushr 22) and 1 == 1) flags.add("EPR Capable")
    val tail = if (flags.isEmpty()) "" else " · ${flags.joinToString(" · ")}"
    val fixed = "工作 %.2f A / 最大 %.2f A".format(Locale.US, ((value ushr 10) and 0x3FF) * 0.01, (value and 0x3FF) * 0.01)
    val pps = "输出 %.2f V / 工作 %.2f A".format(Locale.US, ((value ushr 9) and 0xFFF) * 0.02, (value and 0x7F) * 0.05)
    val body = when {
        pdo == null -> "按固定档：$fixed；按 PPS：$pps"
        (pdo ushr 30) and 0x3 == 1 -> "电池档 工作 %.2f W / 最大 %.2f W".format(Locale.US, ((value ushr 10) and 0x3FF) * 0.25, (value and 0x3FF) * 0.25)
        (pdo ushr 30) and 0x3 == 3 && (pdo ushr 28) and 0x3 == 0 -> "PPS $pps"
        (pdo ushr 30) and 0x3 == 3 && (pdo ushr 28) and 0x3 == 1 -> "EPR AVS 输出 %.2f V / 工作 %.2f A".format(Locale.US, ((value ushr 9) and 0xFFF) * 0.025, (value and 0x7F) * 0.05)
        else -> "${decodePdo(pdo, false, true)}，$fixed"
    }
    return "PDO 位置 $position · $body$tail"
}

private val vdmCommands = mapOf(1 to "Discover Identity", 2 to "Discover SVIDs", 3 to "Discover Modes", 4 to "Enter Mode", 5 to "Exit Mode", 6 to "Attention")

private fun svidLabel(svid: Int): String = when (svid) {
    0xFF00 -> "PD SID"
    0xFF01 -> "DisplayPort"
    0x8087 -> "Intel Thunderbolt"
    0x05AC -> "Apple"
    else -> "SVID 0x%04X".format(Locale.US, svid)
}

private fun vdmShort(value: Int): String {
    val svid = (value ushr 16) and 0xFFFF
    if ((value ushr 15) and 1 == 0) return "Unstructured VDM · ${svidLabel(svid)}"
    val command = value and 0x1F
    val type = when ((value ushr 6) and 0x3) { 0 -> "REQ"; 1 -> "ACK"; 2 -> "NAK"; else -> "BUSY" }
    val name = vdmCommands[command] ?: if (command >= 16) "SVID 命令 $command" else "命令 $command"
    return "$name $type · ${svidLabel(svid)}"
}

private fun decodeVdo(value: Int, index: Int, first: Int, cable: Boolean): String {
    if (index == 0) {
        if ((value ushr 15) and 1 == 0) return "VDM Header · Unstructured · ${svidLabel((value ushr 16) and 0xFFFF)}"
        val major = ((value ushr 13) and 0x3) + 1
        val minor = (value ushr 11) and 0x3
        val position = (value ushr 8) and 0x7
        val positionText = if (position == 0) "" else " · 模式 $position"
        return "VDM Header · ${vdmShort(value)} · VDM $major.$minor$positionText"
    }
    val discoverIdentityAck = (first ushr 15) and 1 == 1 && first and 0x1F == 1 && (first ushr 6) and 0x3 == 1
    if (!discoverIdentityAck) return "VDO"
    return when (index) {
        1 -> {
            val roles = listOfNotNull(if ((value ushr 31) and 1 == 1) "USB Host" else null, if ((value ushr 30) and 1 == 1) "USB Device" else null, if ((value ushr 26) and 1 == 1) "Modal Operation" else null)
            val type = (value ushr 27) and 0x7
            val product = if (cable) when (type) { 3 -> "被动线缆"; 4 -> "有源线缆"; 6 -> "VCONN Powered Device"; else -> "未声明" } else when (type) { 1 -> "PDUSB Hub"; 2 -> "PDUSB Peripheral"; 3 -> "PSD"; 5 -> "Alternate Mode Adapter"; else -> "未声明" }
            "ID Header · VID 0x%04X · %s%s".format(Locale.US, value and 0xFFFF, product, if (roles.isEmpty()) "" else " · ${roles.joinToString(" · ")}")
        }
        2 -> "Cert Stat · XID 0x%08X".format(Locale.US, value)
        3 -> "Product · PID 0x%04X · bcdDevice 0x%04X".format(Locale.US, (value ushr 16) and 0xFFFF, value and 0xFFFF)
        else -> "Product Type VDO"
    }
}

private fun summaryBody(text: String): String {
    val index = text.indexOf(':')
    return if (index >= 0) text.substring(index + 1).trim() else ""
}

private fun le32(raw: ByteArray, offset: Int): Int {
    if (offset + 4 > raw.size) return 0
    return (raw[offset].toInt() and 0xFF) or
        ((raw[offset + 1].toInt() and 0xFF) shl 8) or
        ((raw[offset + 2].toInt() and 0xFF) shl 16) or
        ((raw[offset + 3].toInt() and 0xFF) shl 24)
}

private fun List<Byte>.toIntLe(): Int {
    var value = 0
    for (index in indices.take(4)) value = value or ((this[index].toInt() and 0xFF) shl (index * 8))
    return value
}

private fun hexToBytes(hex: String): ByteArray {
    if (hex.length % 2 != 0) return ByteArray(0)
    return ByteArray(hex.length / 2) { index -> ((Character.digit(hex[index * 2], 16) shl 4) or Character.digit(hex[index * 2 + 1], 16)).toByte() }
}

private fun spacedHex(raw: ByteArray): String = raw.toHexString(HexFormat { upperCase = true; bytes { byteSeparator = " " } })

private fun hex16(value: Int): String = "0x%04X".format(Locale.US, value and 0xFFFF)

private fun binary16(value: Int): String = binary(value, 16)

private fun hex32(value: Int): String = "0x%08X".format(Locale.US, value)

private fun binary32(value: Int): String = binary(value, 32)

private fun binary(value: Int, bits: Int): String = value.toUInt().toString(2).padStart(bits, '0').chunked(4).joinToString(" ")
