package com.powerz.link.data

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

object UdpDiscovery {
    private val magic = byteArrayOf(0x50, 0x5A, 0x44, 0x53)
    private const val version = 1
    private const val kindRequest = 1
    private const val kindResponse = 2

    suspend fun discover(port: Int, timeoutMs: Long = 2200): List<DiscoveredServer> = withContext(Dispatchers.IO) {
        val nonce = Random.nextInt()
        val request = ByteBuffer.allocate(10).order(ByteOrder.LITTLE_ENDIAN).apply {
            put(magic)
            put(version.toByte())
            put(kindRequest.toByte())
            putInt(nonce)
        }.array()
        val found = LinkedHashMap<String, DiscoveredServer>()
        DatagramSocket().use { socket ->
            socket.broadcast = true
            socket.soTimeout = 250
            for (target in broadcastTargets()) {
                try {
                    socket.send(DatagramPacket(request, request.size, target, port))
                } catch (_: Exception) {
                }
            }
            val deadline = System.currentTimeMillis() + timeoutMs
            val buffer = ByteArray(512)
            while (System.currentTimeMillis() < deadline) {
                val packet = DatagramPacket(buffer, buffer.size)
                try {
                    socket.receive(packet)
                } catch (_: SocketTimeoutException) {
                    continue
                } catch (_: Exception) {
                    break
                }
                val parsed = parseResponse(packet.data, packet.length, nonce) ?: continue
                val host = packet.address?.hostAddress ?: continue
                found["$host:${parsed.port}"] = parsed.copy(host = host)
            }
        }
        found.values.toList()
    }

    private fun parseResponse(data: ByteArray, length: Int, nonce: Int): DiscoveredServer? {
        if (length < 16) return null
        if (data[0] != magic[0] || data[1] != magic[1] || data[2] != magic[2] || data[3] != magic[3]) return null
        if ((data[4].toInt() and 0xFF) != version || (data[5].toInt() and 0xFF) != kindResponse) return null
        val buffer = ByteBuffer.wrap(data, 0, length).order(ByteOrder.LITTLE_ENDIAN)
        buffer.position(6)
        if (buffer.int != nonce) return null
        val port = buffer.short.toInt() and 0xFFFF
        buffer.get()
        buffer.get()
        val connected = buffer.get().toInt() != 0
        val nameLen = buffer.get().toInt() and 0xFF
        if (length < 16 + nameLen) return null
        val name = String(data, 16, nameLen, Charsets.UTF_8)
        return DiscoveredServer(name, "", port, connected)
    }

    private fun broadcastTargets(): List<InetAddress> {
        val targets = LinkedHashMap<String, InetAddress>()
        try {
            targets["global"] = InetAddress.getByName("255.255.255.255")
        } catch (_: Exception) {
        }
        try {
            for (nic in NetworkInterface.getNetworkInterfaces()) {
                if (!nic.isUp || nic.isLoopback) continue
                for (address in nic.interfaceAddresses) {
                    val broadcast = address.broadcast ?: continue
                    targets[broadcast.hostAddress ?: continue] = broadcast
                }
            }
        } catch (_: Exception) {
        }
        return targets.values.toList()
    }
}
