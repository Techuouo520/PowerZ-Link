package com.powerz.link.notify

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import com.powerz.link.MainActivity
import com.powerz.link.R
import com.powerz.link.data.MeterSample
import com.powerz.link.data.displayCurrent
import java.util.Locale
import org.json.JSONObject

class Notifier(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    fun createChannel() {
        val channel = NotificationChannel(CHANNEL_ID, context.getString(R.string.channel_service), NotificationManager.IMPORTANCE_LOW)
        channel.description = context.getString(R.string.channel_service_desc)
        channel.setShowBadge(false)
        manager.createNotificationChannel(channel)
    }

    fun build(sample: MeterSample?, statusText: String, serverName: String?, island: Boolean, reverse: Boolean = false): Notification {
        val title = serverName?.takeIf { it.isNotBlank() } ?: context.getString(R.string.notif_title)
        val content = if (sample != null) "${v(sample.vbusV)} V · ${a(displayCurrent(sample.ibusA, reverse))} A · ${w(sample.powerMagnitude)} W" else statusText
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pending = PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val builder = Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(content)
            .setSubText(if (sample != null) statusText else null)
            .setContentIntent(pending)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        if (island && sample != null && Island.isSupported()) {
            val extras = Bundle()
            extras.putString("miui.focus.param", focusParam(sample, reverse))
            val pics = Bundle()
            pics.putParcelable("miui.focus.pic_powerz", Icon.createWithResource(context, R.drawable.ic_island))
            extras.putBundle("miui.focus.pics", pics)
            builder.addExtras(extras)
        }
        return builder.build()
    }

    fun update(notification: Notification) {
        manager.notify(NOTIFICATION_ID, notification)
    }

    private fun focusParam(sample: MeterSample, reverse: Boolean): String {
        val power = "${w(sample.powerMagnitude)} W"
        val detail = "${v(sample.vbusV)} V · ${a(displayCurrent(sample.ibusA, reverse))} A"
        val payload = JSONObject()
        val params = JSONObject()
        params.put("protocol", 1)
        params.put("business", "powerz_link")
        params.put("enableFloat", false)
        params.put("updatable", true)
        params.put("ticker", power)
        params.put("tickerPic", "miui.focus.pic_powerz")
        params.put("aodTitle", power)
        params.put("aodPic", "miui.focus.pic_powerz")
        val textInfo = JSONObject()
        textInfo.put("frontTitle", "实时功率")
        textInfo.put("title", power)
        textInfo.put("content", detail)
        textInfo.put("useHighLight", true)
        val area = JSONObject()
        area.put("type", 1)
        area.put("picInfo", JSONObject().put("type", 1).put("pic", "miui.focus.pic_powerz"))
        area.put("miui.focus.paramtextInfo", textInfo)
        area.put("textInfo", textInfo)
        val big = JSONObject()
        big.put("imageTextInfoLeft", area)
        big.put("picInfo", JSONObject().put("type", 1).put("pic", "miui.focus.pic_powerz"))
        val small = JSONObject()
        small.put("picInfo", JSONObject().put("type", 1).put("pic", "miui.focus.pic_powerz"))
        val island = JSONObject()
        island.put("islandProperty", 1)
        island.put("bigIslandArea", big)
        island.put("smallIslandArea", small)
        params.put("param_island", island)
        val base = JSONObject()
        base.put("title", "PowerZ Link")
        base.put("content", "$power  $detail")
        base.put("colorTitle", "#4CC2FF")
        base.put("type", 2)
        params.put("baseInfo", base)
        payload.put("param_v2", params)
        return payload.toString()
    }

    private fun v(value: Double): String = String.format(Locale.US, "%.3f", if (kotlin.math.abs(value) < 0.0005) 0.0 else value)

    private fun a(value: Double): String = String.format(Locale.US, "%.3f", if (kotlin.math.abs(value) < 0.0005) 0.0 else value)

    private fun w(value: Double): String = String.format(Locale.US, "%.2f", value)

    companion object {
        const val CHANNEL_ID = "powerz_link_service"
        const val NOTIFICATION_ID = 1001
    }
}

object Island {
    fun isSupported(): Boolean {
        val maker = Build.MANUFACTURER.lowercase(Locale.ROOT)
        if (!maker.contains("xiaomi") && !maker.contains("redmi") && !maker.contains("poco")) return false
        val version = property("ro.mi.os.version.name") ?: property("ro.miui.ui.version.name") ?: return false
        return version.startsWith("OS") || version.startsWith("V")
    }

    @SuppressLint("PrivateApi")
    private fun property(key: String): String? {
        return try {
            val cls = Class.forName("android.os.SystemProperties")
            val method = cls.getMethod("get", String::class.java)
            (method.invoke(null, key) as? String)?.takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        }
    }
}
