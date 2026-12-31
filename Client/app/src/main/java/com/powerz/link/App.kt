package com.powerz.link

import android.app.Application
import com.powerz.link.data.LinkPrefs
import com.powerz.link.data.LinkRepository
import com.powerz.link.notify.Notifier

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        LinkRepository.update { it.copy(mode = LinkPrefs(this).mode) }
        Notifier(this).createChannel()
    }
}
