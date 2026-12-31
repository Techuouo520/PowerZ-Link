package com.powerz.link

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import com.powerz.link.data.ConnState
import com.powerz.link.data.LinkMode
import com.powerz.link.data.LinkPrefs
import com.powerz.link.data.LinkRepository
import com.powerz.link.data.LinkService
import com.powerz.link.data.UsbLink
import com.powerz.link.ui.AppRoot

class MainActivity : ComponentActivity() {
    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { connectIfNeeded(intent) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { AppRoot() }
        if (savedInstanceState != null) return
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            connectIfNeeded(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == UsbManager.ACTION_USB_DEVICE_ATTACHED) connectIfNeeded(intent)
    }

    private fun connectIfNeeded(intent: Intent) {
        if (LinkRepository.state.value.conn != ConnState.IDLE) return
        val prefs = LinkPrefs(this)
        val attached = intent.action == UsbManager.ACTION_USB_DEVICE_ATTACHED
        val meterPresent by lazy { runCatching { UsbLink.find(getSystemService(UsbManager::class.java)) }.getOrNull() != null }
        if (attached && meterPresent) {
            prefs.mode = LinkMode.USB
            LinkRepository.update { it.copy(mode = LinkMode.USB) }
        }
        if (!prefs.autoConnect) return
        val ready = when (prefs.mode) {
            LinkMode.USB -> meterPresent
            LinkMode.LAN -> prefs.host.isNotBlank()
        }
        if (ready) LinkService.start(this)
    }
}
