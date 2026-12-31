package com.powerz.link.data

import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

internal data class CdcState(val state: Int = 0, val message: String = "", val pdos: List<TriggerPdo> = emptyList(), val sent: PowerRequest? = null)

internal class CdcTrigger(
    private val scope: CoroutineScope,
    private val open: () -> CdcPort,
    private val publish: (CdcState) -> Unit,
    private val log: (String) -> Unit,
    private val warn: (String) -> Unit,
    private val spacingMs: Long = 500L,
    private val readyTimeoutMs: Long = 9000L,
) {
    private var job: Job? = null
    private var queue: Channel<ByteArray>? = null

    @Synchronized
    fun submit(payload: ByteArray): Boolean {
        if (!scope.isActive || payload.isEmpty()) return false
        return when (payload[0].toInt()) {
            0 -> {
                val config = CdcProtocol.config(payload) ?: return false
                if (job?.isCompleted == false) return false
                val commands = Channel<ByteArray>(8)
                queue = commands
                job = scope.launch { run(config, commands) }
                true
            }
            3 -> {
                stop()
                true
            }
            else -> queue?.trySend(payload)?.isSuccess == true
        }
    }

    @Synchronized
    fun stop() {
        job?.cancel()
        queue?.cancel()
        queue = null
    }

    private suspend fun run(config: String, commands: Channel<ByteArray>) {
        var result = CdcState()
        publish(CdcState(1, "启动中"))
        try {
            open().use { port ->
                try {
                    session(port, config, commands)
                } finally {
                    port.write(CdcProtocol.line("pdm close"))
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            val message = if (e is IOException) e.message ?: "串口通信失败" else "串口不可用"
            result = CdcState(3, message)
            log(message)
        } finally {
            commands.cancel()
            if (scope.isActive) publish(result)
        }
    }

    private suspend fun session(port: CdcPort, config: String, commands: Channel<ByteArray>) {
        val lines = CdcLines()
        val buffer = ByteArray(512)
        var state = CdcState(1, "启动中")
        var nextIndex = 1
        var waiting = false
        var awaitingPdos = false
        var deadline = 0L

        fun update(next: CdcState) {
            state = next
            publish(next)
        }

        suspend fun write(command: String) {
            currentCoroutineContext().ensureActive()
            port.write(CdcProtocol.line(command))
            log("> $command")
        }

        suspend fun read(timeout: Int): List<String> {
            currentCoroutineContext().ensureActive()
            val count = port.read(buffer, timeout)
            if (count <= 0) {
                delay(8)
                return emptyList()
            }
            val replies = mutableListOf<String>()
            lines.consume(buffer, count) { replies.add(it) }
            return replies
        }

        suspend fun prepare(command: String) {
            write(command)
            val end = System.nanoTime() + spacingMs * 1_000_000
            while (System.nanoTime() < end) {
                read(40).forEach(log)
            }
        }

        suspend fun refresh() {
            nextIndex = 1
            awaitingPdos = true
            deadline = System.nanoTime() + readyTimeoutMs * 1_000_000
            update(CdcState(2, "读取档位中"))
            write("pd pdo")
        }

        prepare("pdm open")
        prepare(config)
        write("entry pd")
        waiting = true
        deadline = System.nanoTime() + readyTimeoutMs * 1_000_000
        while (currentCoroutineContext().isActive) {
            if ((waiting || awaitingPdos) && System.nanoTime() > deadline) {
                throw IOException(if (waiting) "未收到 PD 响应" else "未读到档位")
            }
            val payload = commands.tryReceive().getOrNull()
            if (payload != null && !waiting) {
                when (payload[0].toInt()) {
                    1 -> refresh()
                    2 -> {
                        val target = PowerRequest.decode(payload)
                        val command = target?.let { CdcProtocol.request(it, state.pdos) }
                        if (command != null) {
                            write(command)
                            update(state.copy(state = 4, sent = target, message = "已发送"))
                        } else warn("请重新选档")
                    }
                    4 -> {
                        val command = payload.decodeToString(1).trim()
                        when {
                            command == "pd pdo" -> refresh()
                            command == "pdm close" -> return
                            command.isNotEmpty() && command.length <= 120 && command.all { it.code in 32..126 } -> write(command)
                            else -> warn("串口命令无效")
                        }
                    }
                    5 -> CdcProtocol.config(payload)?.let { write(it) }
                }
            }
            for (line in read(70)) {
                currentCoroutineContext().ensureActive()
                log(line)
                when {
                    line.startsWith("ready", true) && waiting -> {
                        waiting = false
                        refresh()
                    }
                    waiting -> Unit
                    line.startsWith("max power", true) -> {
                        nextIndex = 1
                        awaitingPdos = true
                        deadline = System.nanoTime() + readyTimeoutMs * 1_000_000
                        update(CdcState(2, "读取档位中"))
                    }
                    line.startsWith("Fixed:", true) || line.startsWith("PPS:", true) -> {
                        val pdo = CdcProtocol.parsePdo(line, nextIndex++)
                        if (pdo != null) {
                            awaitingPdos = false
                            update(state.copy(pdos = state.pdos + pdo, message = "已就绪"))
                        }
                    }
                    line.startsWith("AVS:", true) || line.startsWith("Variable:", true) || line.startsWith("Battery:", true) -> nextIndex++
                    line.startsWith("error", true) || line.startsWith("reject", true) -> {
                        update(state.copy(state = 2, sent = null, message = "请求失败"))
                        warn("请求失败")
                    }
                }
            }
        }
    }
}
