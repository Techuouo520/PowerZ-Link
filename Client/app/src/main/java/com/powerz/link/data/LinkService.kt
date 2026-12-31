package com.powerz.link.data

import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.IBinder
import android.os.SystemClock
import androidx.core.content.ContextCompat
import com.powerz.link.notify.Notifier
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.io.EOFException
import java.net.ConnectException
import java.net.InetSocketAddress
import java.net.NoRouteToHostException
import java.net.Socket
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import kotlin.math.min
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

class LinkService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private lateinit var prefs: LinkPrefs
    private lateinit var notifier: Notifier
    private var loopJob: Job? = null
    @Volatile private var connection: Connection? = null
    @Volatile private var usbLink: UsbLink? = null
    @Volatile private var socket: Socket? = null
    @Volatile private var stopping = false
    private var finalStatus = "未连接"
    private var lastNotifyAt = 0L
    private var lastV = Double.NaN
    private var lastI = Double.NaN
    private var lastStatus = ""
    private var lastReverse = false
    private var lastUiAt = 0L
    private var meterConnected = false
    private val history = SampleHistory()

    override fun onCreate() {
        super.onCreate()
        prefs = LinkPrefs(this)
        notifier = Notifier(this)
        notifier.createChannel()
        startForeground(Notifier.NOTIFICATION_ID, notifier.build(null, "正在连接", null, false))
        scope.launch {
            while (isActive) {
                delay(1000)
                refreshNotification(false)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        stopping = false
        when (intent?.action) {
            ACTION_RECONNECT, ACTION_UPDATE_TARGET -> {
                restartLoop()
            }
            ACTION_TRIGGER -> {
                val payload = intent.getByteArrayExtra(EXTRA_TRIGGER)
                if (payload != null) {
                    val state = LinkRepository.state.value
                    val sent = state.canTrigger && when (state.mode) {
                        LinkMode.USB -> usbLink?.submit(payload) == true
                        LinkMode.LAN -> connection?.commands?.trySend(payload)?.isSuccess == true
                    }
                    if (!sent) LinkRepository.toast("发送失败")
                }
            }
            else -> startLoop()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        stopping = true
        stopLoop()
        scope.cancel()
        LinkRepository.reset(finalStatus)
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun startLoop() {
        if (loopJob?.isActive == true) return
        val previous = loopJob
        val mode = prefs.mode
        finalStatus = "未连接"
        loopJob = scope.launch {
            previous?.join()
            currentCoroutineContext().ensureActive()
            history.clear()
            lastUiAt = 0L
            setState { it.clearSession().copy(mode = mode, conn = ConnState.CONNECTING, statusText = "正在连接") }
            if (mode == LinkMode.LAN) {
                runLoop()
                return@launch
            }
            val reason = try {
                val usb = UsbLink(this@LinkService)
                usbLink = usb
                usb.collect(::usbStatus, ::usbSample, LinkRepository::appendPdEvents)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: SecurityException) {
                "USB 未授权"
            } catch (_: Exception) {
                "USB 连接失败"
            } finally {
                usbLink = null
            }
            withContext(Dispatchers.Main.immediate) {
                finalStatus = reason
                stopSelf()
            }
        }
    }

    private fun usbStatus(conn: ConnState, text: String) {
        history.clear()
        lastUiAt = 0L
        setState { it.clearSession().copy(conn = conn, statusText = text, address = "KM003C") }
    }

    private fun usbSample(reading: HidReading) {
        publish(reading.sample, reading)
    }

    private fun setState(block: (UiState) -> UiState) {
        LinkRepository.update { if (stopping) it else block(it) }
    }

    private fun stopLoop() {
        loopJob?.cancel()
        runCatching { socket?.close() }
        connection = null
    }

    private fun restartLoop() {
        stopLoop()
        startLoop()
    }

    private suspend fun runLoop() {
        var attempt = 0
        var lost = false
        while (currentCoroutineContext().isActive) {
            if (stopping) return
            val host = prefs.host
            val port = prefs.port
            if (host.isBlank()) {
                withContext(Dispatchers.Main.immediate) {
                    finalStatus = "未设置地址"
                    stopSelf()
                }
                return
            }
            val address = "$host:$port"
            setState { it.copy(conn = if (lost) ConnState.RECONNECTING else ConnState.CONNECTING, statusText = if (lost) "正在重新连接" else "正在连接", address = address) }
            var connectedNow = false
            var reason = "连接已断开"
            try {
                val socket = Socket().also { this.socket = it }
                currentCoroutineContext().ensureActive()
                socket.connect(InetSocketAddress(host, port), 5000)
                socket.tcpNoDelay = true
                socket.soTimeout = 15000
                currentCoroutineContext().ensureActive()
                val conn = Connection(socket)
                connection = conn
                attempt = 0
                connectedNow = true
                history.clear()
                meterConnected = false
                lastUiAt = 0L
                setState { it.clearSession().copy(conn = ConnState.CONNECTED, statusText = "等待读数", address = address) }
                if (lost) LinkRepository.toast("已重新连接")
                lost = false
                conn.send(Proto.KIND_HELLO, Proto.hello("PowerZ Link Android"))
                conn.send(Proto.KIND_SET_RATE, Proto.setRate(prefs.rateCode))
                coroutineScope {
                    val commands = launch {
                        try {
                            for (payload in conn.commands) {
                                val state = LinkRepository.state.value
                                if (!state.canTrigger) continue
                                val target = PowerRequest.decode(payload)
                                if (target != null && (state.triggerState !in listOf(2, 4) || state.triggerPdos.none(target::validFor))) {
                                    LinkRepository.toast("请重新选档")
                                    continue
                                }
                                conn.send(Proto.KIND_TRIGGER_CMD, payload)
                                if (target != null || payload.firstOrNull()?.toInt() in listOf(0, 1, 3)) setState { it.copy(lastRequest = target) }
                            }
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (_: Exception) {
                            LinkRepository.toast("发送失败")
                            conn.close()
                        }
                    }
                    val heartbeat = launch {
                        while (isActive) {
                            delay(5000)
                            try {
                                conn.send(Proto.KIND_PING, Proto.ping(System.currentTimeMillis()))
                            } catch (_: Exception) {
                                conn.close()
                                break
                            }
                        }
                    }
                    try {
                        conn.readLoop()
                    } finally {
                        commands.cancel()
                        heartbeat.cancel()
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                reason = friendly(error)
            } finally {
                runCatching { socket?.close() }
                socket = null
                connection = null
            }
            if (stopping || !currentCoroutineContext().isActive) break
            if (connectedNow) {
                LinkRepository.toast("服务端已断开")
                lost = true
            }
            attempt = min(attempt + 1, 5)
            val wait = min(10_000L, 1000L shl attempt)
            setState { it.clearSession().copy(conn = if (lost) ConnState.RECONNECTING else ConnState.ERROR, address = address, statusText = "$reason · ${wait / 1000} 秒后重试") }
            delay(wait)
        }
    }

    private fun friendly(error: Exception): String = when (error) {
        is ConnectException -> "无法连接"
        is NoRouteToHostException -> "网络不可达"
        is SocketTimeoutException -> if (error.message?.contains("connect", true) == true) "连接超时" else "服务端无响应"
        is UnknownHostException -> "地址无法解析"
        is ProtocolException -> "服务端版本不匹配"
        is SocketException -> if (error.message?.contains("unreachable", true) == true) "网络不可达" else "连接中断"
        else -> "连接失败"
    }

    private fun publish(sample: MeterSample, usb: HidReading? = null) {
        if (stopping) return
        val now = SystemClock.elapsedRealtime()
        if (usb == null && lastUiAt != 0L && now - lastUiAt < 100) return
        lastUiAt = now
        val snapshot = history.append(sample)
        setState {
            val source = if (usb == null) it else it.copy(server = USB_INFO, statusText = "已连接", temperatureC = usb.temperatureC, pdStatus = usb.lines, usbCdc = usbLink?.hasCdc == true)
            source.copy(conn = ConnState.CONNECTED, latest = sample, history = snapshot, lastSampleAt = sample.at)
        }
    }

    private fun refreshNotification(force: Boolean) {
        if (stopping) return
        val state = LinkRepository.state.value
        val sample = state.latest
        val now = System.currentTimeMillis()
        val changed = sample != null && (java.lang.Double.isNaN(lastV) || kotlin.math.abs(sample.vbusV - lastV) >= 0.004 || kotlin.math.abs(sample.ibusA - lastI) >= 0.008)
        val reverse = prefs.reverseCurrent
        val statusChanged = state.statusText != lastStatus || reverse != lastReverse
        lastReverse = reverse
        if (!force && !changed && !statusChanged && now - lastNotifyAt < 5000) return
        lastNotifyAt = now
        if (sample != null) {
            lastV = sample.vbusV
            lastI = sample.ibusA
        }
        lastStatus = state.statusText
        notifier.update(notifier.build(sample, state.statusText, state.server?.name, prefs.island, reverse))
    }

    private inner class Connection(private val socket: Socket) {
        private val input = DataInputStream(BufferedInputStream(socket.getInputStream()))
        private val output = BufferedOutputStream(socket.getOutputStream())
        val commands = Channel<ByteArray>(16)
        private val writeMutex = Mutex()
        private var seq = 0

        suspend fun send(kind: Int, payload: ByteArray) {
            withContext(Dispatchers.IO) {
                writeMutex.withLock {
                    val id = seq
                    seq = (seq + 1) and 0xFFFF
                    output.write(Proto.encode(kind, id, payload))
                    output.flush()
                }
            }
        }

        suspend fun readLoop() = withContext(Dispatchers.IO) {
            while (currentCoroutineContext().isActive && !stopping) {
                val frame = try {
                    Proto.readFrame(input)
                } catch (timeout: SocketTimeoutException) {
                    throw timeout
                } catch (eof: EOFException) {
                    null
                }
                if (frame == null) break
                currentCoroutineContext().ensureActive()
                when (frame.kind) {
                    Proto.KIND_INFO -> {
                        val info = Proto.parseInfo(frame.payload)
                        if (stopping) break
                        if (info.connected && !meterConnected) {
                            meterConnected = true
                            LinkRepository.setDiscovered(emptyList())
                        } else if (!info.connected && meterConnected) {
                            meterConnected = false
                            LinkRepository.toast("仪表已断开")
                        }
                        if (!info.connected) history.clear()
                        setState {
                            if (info.connected) it.copy(server = info, conn = ConnState.CONNECTED, statusText = "已连接")
                            else it.clearSession().copy(server = info, address = it.address, conn = ConnState.CONNECTED, statusText = "等待仪表")
                        }
                    }
                    Proto.KIND_STATUS -> {
                        val status = Proto.parseStatus(frame.payload)
                        setState { it.copy(statusText = if (it.server?.connected == false) "等待仪表" else if (status.state == 0) "已连接" else status.text, conn = ConnState.CONNECTED) }
                    }
                    Proto.KIND_TELEMETRY -> {
                        val telemetry = Proto.parseTelemetry(frame.payload)
                        setState { it.copy(temperatureC = if (it.online && telemetry.valid) telemetry.tempC else null) }
                    }
                    Proto.KIND_PD_STATUS -> {
                        val status = Proto.parsePdStatus(frame.payload)
                        setState { it.copy(pdStatus = if (it.online && status.tMs != 0L) status else null) }
                    }
                    Proto.KIND_PD_EVENTS -> {
                        val records = Proto.parsePdEvents(frame.payload)
                        if (!stopping && meterConnected) LinkRepository.appendPdEvents(records)
                    }
                    Proto.KIND_TRIGGER_STATE -> {
                        val state = Proto.parseTriggerState(frame.payload)
                        setState { it.copy(triggerState = state.state, triggerText = state.text, lastRequest = it.lastRequest.takeIf { state.state == 4 }) }
                    }
                    Proto.KIND_TRIGGER_PDO -> {
                        val pdos = Proto.parseTriggerPdos(frame.payload)
                        setState { it.copy(triggerPdos = pdos, lastRequest = it.lastRequest?.takeIf { request -> pdos.any(request::validFor) }) }
                    }
                    Proto.KIND_TRIGGER_LOG -> {
                        if (!stopping) LinkRepository.appendTriggerLog(Proto.parseTriggerLog(frame.payload))
                    }
                    Proto.KIND_SAMPLES -> {
                        if (meterConnected) Proto.parseSamples(frame.payload, System.currentTimeMillis()).samples.lastOrNull()?.let { publish(it) }
                    }
                    Proto.KIND_PONG -> Unit
                }
            }
        }

        fun close() {
            try {
                socket.close()
            } catch (_: Exception) {
            }
        }
    }

    companion object {
        const val ACTION_START = "com.powerz.link.START"
        const val ACTION_RECONNECT = "com.powerz.link.RECONNECT"
        const val ACTION_UPDATE_TARGET = "com.powerz.link.UPDATE_TARGET"
        const val ACTION_TRIGGER = "com.powerz.link.TRIGGER"
        const val EXTRA_TRIGGER = "trigger"

        private val USB_INFO = ServerInfo("KM003C", "", 0xFF, 1, true)

        fun start(context: Context) {
            val intent = Intent(context, LinkService::class.java).setAction(ACTION_START)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LinkService::class.java))
            LinkRepository.reset()
        }

        fun reconnect(context: Context) {
            val intent = Intent(context, LinkService::class.java).setAction(ACTION_RECONNECT)
            ContextCompat.startForegroundService(context, intent)
        }

        fun updateTarget(context: Context) {
            val intent = Intent(context, LinkService::class.java).setAction(ACTION_UPDATE_TARGET)
            ContextCompat.startForegroundService(context, intent)
        }

        fun trigger(context: Context, payload: ByteArray) {
            if (!LinkRepository.state.value.canTrigger) {
                LinkRepository.toast("未连接")
                return
            }
            val intent = Intent(context, LinkService::class.java).setAction(ACTION_TRIGGER).putExtra(EXTRA_TRIGGER, payload)
            ContextCompat.startForegroundService(context, intent)
        }
    }
}
