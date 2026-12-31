package com.powerz.link.data

import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import java.io.IOException

internal class UsbCdc private constructor(
    private val device: UsbDevice,
    private val control: UsbInterface,
    private val data: UsbInterface,
    private val input: UsbEndpoint,
    private val output: UsbEndpoint,
) {
    fun open(manager: UsbManager): CdcPort {
        // A separate handle keeps bulk transfers out of the HID request queue.
        val connection = manager.openDevice(device) ?: throw IOException("无法打开串口")
        val port = Port(connection)
        try {
            if (!connection.claimInterface(control, true) || !connection.claimInterface(data, true)) throw IOException("串口被占用")
            val coding = byteArrayOf(0, 0xC2.toByte(), 1, 0, 0, 0, 8)
            connection.controlTransfer(0x21, 0x20, 0, control.id, coding, coding.size, 350)
            connection.controlTransfer(0x21, 0x22, 3, control.id, null, 0, 350)
            return port
        } catch (error: Exception) {
            port.close()
            throw error
        }
    }

    private inner class Port(private val connection: UsbDeviceConnection) : CdcPort {
        override fun write(bytes: ByteArray) {
            if (connection.bulkTransfer(output, bytes, bytes.size, 1000) != bytes.size) throw IOException("串口发送失败")
        }

        override fun read(buffer: ByteArray, timeoutMs: Int): Int {
            return connection.bulkTransfer(input, buffer, minOf(buffer.size, input.maxPacketSize), timeoutMs)
        }

        override fun close() {
            try {
                connection.releaseInterface(data)
                connection.releaseInterface(control)
            } finally {
                connection.close()
            }
        }
    }

    companion object {
        fun find(device: UsbDevice): UsbCdc? {
            if (device.vendorId != HidProtocol.VENDOR || device.productId != HidProtocol.PRODUCT) return null
            val interfaces = List(device.interfaceCount, device::getInterface)
            val control = interfaces.firstOrNull { it.interfaceClass == UsbConstants.USB_CLASS_COMM } ?: return null
            val data = interfaces.firstOrNull { it.interfaceClass == UsbConstants.USB_CLASS_CDC_DATA } ?: return null
            val endpoints = List(data.endpointCount, data::getEndpoint).filter { it.type == UsbConstants.USB_ENDPOINT_XFER_BULK }
            val input = endpoints.firstOrNull { it.direction == UsbConstants.USB_DIR_IN } ?: return null
            val output = endpoints.firstOrNull { it.direction == UsbConstants.USB_DIR_OUT } ?: return null
            return UsbCdc(device, control, data, input, output)
        }
    }
}
