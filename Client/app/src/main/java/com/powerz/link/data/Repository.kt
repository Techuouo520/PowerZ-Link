package com.powerz.link.data

import android.content.Context
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

object LinkRepository {
    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()
    private val _events = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val events: SharedFlow<String> = _events.asSharedFlow()

    fun update(block: (UiState) -> UiState) {
        _state.update(block)
    }

    fun toast(text: String) {
        _events.tryEmit(text)
    }

    fun appendPdEvents(records: List<PdRecord>) {
        if (records.isEmpty()) return
        val now = System.currentTimeMillis()
        val stamped = records.map { if (it.at == 0L) it.copy(at = now) else it }
        _state.update { current ->
            val merged = (current.pdEvents + stamped).takeLast(200)
            current.copy(pdEvents = merged)
        }
    }

    fun clearPdEvents() {
        _state.update { it.copy(pdEvents = emptyList()) }
    }

    fun setTriggerState(state: Int, text: String) {
        _state.update { it.copy(triggerState = state, triggerText = text) }
    }

    fun setTriggerPdos(pdos: List<TriggerPdo>) {
        _state.update { it.copy(triggerPdos = pdos) }
    }

    fun appendTriggerLog(line: String) {
        if (line.isBlank()) return
        _state.update { it.copy(triggerLogs = (it.triggerLogs + line).takeLast(120)) }
    }

    fun clearTrigger() {
        _state.update { it.copy(triggerState = 0, triggerText = "PD 诱骗未启动", triggerPdos = emptyList(), triggerLogs = emptyList(), lastRequest = null) }
    }

    fun setDiscovering(value: Boolean) {
        _state.update { it.copy(discovering = value) }
    }

    fun setDiscovered(value: List<DiscoveredServer>) {
        _state.update { it.copy(discovered = value) }
    }

    fun reset(message: String = "未连接") {
        _state.update { it.clearSession().copy(statusText = message) }
    }
}

class LinkPrefs(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("powerz_link", Context.MODE_PRIVATE)

    var reverseCurrent: Boolean
        get() = prefs.getBoolean("reverse_current", false)
        set(value) = prefs.edit { putBoolean("reverse_current", value) }

    var appearance: Int
        get() = prefs.getInt("appearance", 0).coerceIn(0, 2)
        set(value) = prefs.edit { putInt("appearance", value) }

    var usbHz: Int
        get() = prefs.getInt("usb_hz", 10).takeIf { it == 2 || it == 5 || it == 10 } ?: 10
        set(value) = prefs.edit { putInt("usb_hz", value) }

    var mode: LinkMode
        get() = if (prefs.getBoolean("usb", host.isBlank())) LinkMode.USB else LinkMode.LAN
        set(value) = prefs.edit { putBoolean("usb", value == LinkMode.USB) }

    var host: String
        get() = prefs.getString("host", "") ?: ""
        set(value) = prefs.edit { putString("host", value.trim()) }

    var port: Int
        get() = prefs.getInt("port", 47820)
        set(value) = prefs.edit { putInt("port", value) }

    var discoveryPort: Int
        get() = prefs.getInt("discovery_port", 47821)
        set(value) = prefs.edit { putInt("discovery_port", value) }

    var rateCode: Int
        get() = prefs.getInt("rate_code", 2)
        set(value) = prefs.edit { putInt("rate_code", value) }

    var autoConnect: Boolean
        get() = prefs.getBoolean("auto_connect", true)
        set(value) = prefs.edit { putBoolean("auto_connect", value) }

    var island: Boolean
        get() = prefs.getBoolean("island", true)
        set(value) = prefs.edit { putBoolean("island", value) }
}
