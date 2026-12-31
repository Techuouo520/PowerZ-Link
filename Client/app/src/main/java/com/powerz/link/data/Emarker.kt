package com.powerz.link.data

data class EmarkerInfo(
    val vendorId: Int,
    val productId: Int,
    val bcdDevice: Int,
    val productType: String,
    val certificationXid: Long,
    val activeCable: Boolean,
    val speed: String,
    val currentAmps: Double,
    val maxVoltageVolts: Int,
    val maxWatts: Int,
    val vbusThrough: Boolean,
    val rawHex: String,
    val at: Long,
)

fun decodeEmarker(record: PdRecord): EmarkerInfo? {
    if (record.kind != 2 || record.sop != 1) return null
    val raw = emarkerHexToBytes(record.rawHex)
    if (raw.size < 6 + 16) return null
    val header = emarkerLe16(raw, 0)
    if ((header and 0x1F) != 15) return null
    val objects = (header ushr 12) and 0x7
    if (objects < 5) return null
    val vdm = emarkerLe32(raw, 2)
    if ((vdm ushr 16) and 0xFFFF != 0xFF00) return null
    if ((vdm and 0x1F) != 1) return null
    val idHeader = emarkerLe32(raw, 6)
    val certStat = emarkerLe32(raw, 10)
    val product = emarkerLe32(raw, 14)
    val cable = emarkerLe32(raw, 18)
    val productTypeBits = (idHeader ushr 27) and 0x7
    val active = productTypeBits == 4
    val productType = when (productTypeBits) {
        1 -> "USB Hub"
        2 -> "USB 外设"
        3 -> "被动线缆"
        4 -> "主动线缆"
        5 -> "Alternate Mode 适配器"
        6 -> "VCONN 供电设备"
        else -> "未知（$productTypeBits）"
    }
    val vendorId = idHeader and 0xFFFF
    val productId = (product ushr 16) and 0xFFFF
    val bcdDevice = product and 0xFFFF
    val speedBits = cable and 0x7
    val speed = when (speedBits) {
        1 -> "USB 3.2 Gen 1（5 Gbps）"
        2 -> "USB 3.2 Gen 2（10 Gbps）"
        3 -> "USB4 Gen 3（20/40 Gbps）"
        4 -> "USB4 Gen 4（40/80 Gbps）"
        else -> "USB 2.0"
    }
    val currentBits = (cable ushr 5) and 0x3
    val current = when (currentBits) {
        1 -> 3.0
        2 -> 5.0
        else -> 0.9
    }
    val voltageBits = (cable ushr 9) and 0x3
    val maxVoltage = when (voltageBits) {
        1 -> 30
        2 -> 40
        3 -> 50
        else -> 20
    }
    val maxWatts = (maxVoltage * current).toInt()
    return EmarkerInfo(
        vendorId = vendorId,
        productId = productId,
        bcdDevice = bcdDevice,
        productType = productType,
        certificationXid = certStat.toLong() and 0xFFFF_FFFFL,
        activeCable = active,
        speed = speed,
        currentAmps = current,
        maxVoltageVolts = maxVoltage,
        maxWatts = maxWatts,
        vbusThrough = (cable ushr 4) and 1 == 1,
        rawHex = record.rawHex,
        at = record.at,
    )
}

private fun emarkerLe16(raw: ByteArray, offset: Int): Int = (raw[offset].toInt() and 0xFF) or ((raw[offset + 1].toInt() and 0xFF) shl 8)

private fun emarkerLe32(raw: ByteArray, offset: Int): Int = (raw[offset].toInt() and 0xFF) or
    ((raw[offset + 1].toInt() and 0xFF) shl 8) or
    ((raw[offset + 2].toInt() and 0xFF) shl 16) or
    ((raw[offset + 3].toInt() and 0xFF) shl 24)

private fun emarkerHexToBytes(hex: String): ByteArray {
    if (hex.length % 2 != 0) return ByteArray(0)
    return ByteArray(hex.length / 2) { index -> ((Character.digit(hex[index * 2], 16) shl 4) or Character.digit(hex[index * 2 + 1], 16)).toByte() }
}
