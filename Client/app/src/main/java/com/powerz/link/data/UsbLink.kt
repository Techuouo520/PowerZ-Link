package com.powerz.link.data

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.hardware.usb.UsbRequest
import android.os.SystemClock
import androidx.core.content.ContextCompat
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.TimeoutException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withTimeoutOrNull

class UsbLink(private val context: Context) {
    private val manager = context.getSystemService(UsbManager::class.java)
    private var pollPd = true
    @Volatile private var trigger: CdcTrigger? = null
    val hasCdc: Boolean get() = trigger != null

    fun submit(payload: ByteArray): Boolean = trigger?.submit(payload) == true

    suspend fun collect(status: (ConnState, String) -> Unit, sample: (HidReading) -> Unit, events: (List<PdRecord>) -> Unit): String {
        if (!context.packageManager.hasSystemFeature(PackageManager.FEATURE_USB_HOST) || manager == null) return "不支持 USB 主机"
        var retry = 0
        var connected = false
        while (currentCoroutineContext().isActive) {
            val device = find(manager)
            if (device == null) {
                pollPd = true
                if (connected) LinkRepository.toast("仪表已断开")
                connected = false
                retry = 0
                status(ConnState.CONNECTING, "等待接入 KM003C")
                do {
                    delay(1500)
                } while (find(manager) == null)
                continue
            }
            val endpoints = endpoints(device) ?: return "未找到 HID 接口"
            if (!manager.hasPermission(device)) {
                status(ConnState.CONNECTING, "等待 USB 授权")
                if (!authorize(device)) {
                    if (find(manager)?.deviceId != device.deviceId) continue
                    return "USB 未授权"
                }
            }
            status(ConnState.CONNECTING, "正在读取")
            try {
                val connection = manager.openDevice(device) ?: throw IOException("无法打开仪表")
                try {
                    if (!connection.claimInterface(endpoints.hid, true)) throw IOException("HID 接口占用中")
                    try {
                        stream(device, connection, endpoints, {
                            retry = 0
                            connected = true
                            sample(it)
                        }, events)
                    } finally {
                        connection.releaseInterface(endpoints.hid)
                    }
                } finally {
                    connection.close()
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: SecurityException) {
                return "USB 未授权"
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                if (find(manager)?.deviceId != device.deviceId) continue
                val reason = if (error is IOException) error.message ?: "读取失败" else "仪表无响应"
                status(ConnState.RECONNECTING, "$reason，重试中")
                delay(1000L shl retry)
                retry = (retry + 1).coerceAtMost(3)
            }
        }
        return "已断开"
    }

    private suspend fun authorize(device: UsbDevice): Boolean {
        val response = CompletableDeferred<Unit>()
        val action = "${context.packageName}.USB_PERMISSION.${device.deviceId}"
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action == action) response.complete(Unit)
            }
        }
        val intent = Intent(action).setPackage(context.packageName)
        val pending = PendingIntent.getBroadcast(context, device.deviceId, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_CANCEL_CURRENT)
        ContextCompat.registerReceiver(context, receiver, IntentFilter(action), ContextCompat.RECEIVER_NOT_EXPORTED)
        try {
            manager.requestPermission(device, pending)
            withTimeoutOrNull(60_000) {
                while (!response.isCompleted && find(manager)?.deviceId == device.deviceId && !manager.hasPermission(device)) {
                    withTimeoutOrNull(1000) { response.await() }
                }
            }
            return manager.hasPermission(device)
        } finally {
            context.unregisterReceiver(receiver)
            pending.cancel()
        }
    }

    private suspend fun stream(device: UsbDevice, connection: UsbDeviceConnection, endpoints: Endpoints, sample: (HidReading) -> Unit, events: (List<PdRecord>) -> Unit) {
        val input = UsbRequest()
        val output = UsbRequest()
        try {
            if (!input.initialize(connection, endpoints.input) || !output.initialize(connection, endpoints.output)) throw IOException("HID 初始化失败")
            val reader = HidReader({ transfer(connection, output, it) }, { transfer(connection, input, it) })
            coroutineScope {
                val cdc = UsbCdc.find(device)
                val session = if (cdc == null) null else CdcTrigger(this, { cdc.open(manager) }, { value ->
                    if (isActive) LinkRepository.update { state ->
                        if (state.mode != LinkMode.USB || !state.online) state
                        else state.copy(triggerState = value.state, triggerText = value.message, triggerPdos = value.pdos, lastRequest = value.sent)
                    }
                }, LinkRepository::appendTriggerLog, LinkRepository::toast)
                trigger = session
                try {
                    poll(reader, sample, events)
                } finally {
                    trigger = null
                    session?.stop()
                }
            }
        } finally {
            input.close()
            output.close()
        }
    }

    private suspend fun poll(reader: HidReader, sample: (HidReading) -> Unit, events: (List<PdRecord>) -> Unit) {
        val interval = 1000L / LinkPrefs(context).usbHz
        val start = SystemClock.elapsedRealtime()
        var lastPd = start
        while (currentCoroutineContext().isActive) {
            val tick = SystemClock.elapsedRealtime()
            val reading = reader.adc(tick - start, System.currentTimeMillis())
            currentCoroutineContext().ensureActive()
            sample(reading)
            if (pollPd && tick - lastPd >= 1000) {
                lastPd = tick
                try {
                    val records = reader.events()
                    currentCoroutineContext().ensureActive()
                    if (records.isNotEmpty()) events(records)
                } catch (_: IOException) {
                    pollPd = false
                } catch (timeout: TimeoutException) {
                    pollPd = false
                    throw timeout
                }
            }
            delay((interval - (SystemClock.elapsedRealtime() - tick)).coerceAtLeast(1L))
        }
    }

    private fun transfer(connection: UsbDeviceConnection, request: UsbRequest, buffer: ByteBuffer) {
        if (!request.queue(buffer)) throw IOException("USB 传输失败")
        try {
            if (connection.requestWait(800) !== request) throw IOException("USB 读取失败")
        } catch (error: Exception) {
            if (request.cancel()) runCatching { connection.requestWait(100) }
            throw error
        }
    }

    private data class Endpoints(val hid: UsbInterface, val input: UsbEndpoint, val output: UsbEndpoint)

    private fun endpoints(device: UsbDevice): Endpoints? {
        for (index in 0 until device.interfaceCount) {
            val hid = device.getInterface(index)
            if (hid.interfaceClass != UsbConstants.USB_CLASS_HID) continue
            val endpoints = List(hid.endpointCount) { hid.getEndpoint(it) }.filter { it.type == UsbConstants.USB_ENDPOINT_XFER_INT && it.maxPacketSize >= HidProtocol.REPORT_SIZE }
            val input = endpoints.firstOrNull { it.direction == UsbConstants.USB_DIR_IN } ?: continue
            val output = endpoints.firstOrNull { it.direction == UsbConstants.USB_DIR_OUT } ?: continue
            return Endpoints(hid, input, output)
        }
        return null
    }

    companion object {
        fun find(manager: UsbManager?): UsbDevice? = manager?.deviceList?.values?.firstOrNull { it.vendorId == HidProtocol.VENDOR && it.productId == HidProtocol.PRODUCT }
    }
}
