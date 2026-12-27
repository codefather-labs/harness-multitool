package dev.ultimatool.android.harness

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import dev.ultimatool.android.MainActivity
import java.util.concurrent.atomic.AtomicInteger

/**
 * Posts native Android notifications for Plan Mode exits, Debug Pipeline results,
 * agent turn completions, and remote daemon callback events (CON-254, journal#3188 & journal#3189).
 */
class PipelineNotificationHelper(private val context: Context) {
    companion object {
        const val CHANNEL_ID = "ultimatool_pipeline_results"
        private val nextId = AtomicInteger(25400)
    }

    init {
        ensureChannel()
    }

    fun notify(title: String, body: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) return
        }
        val mgr = context.getSystemService(NotificationManager::class.java) ?: return
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pending = PendingIntent.getActivity(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            android.app.Notification.Builder(context, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.Builder(context)
        }
        val notification = builder
            .setContentTitle(title)
            .setContentText(body.take(180))
            .setStyle(android.app.Notification.BigTextStyle().bigText(body.take(600)))
            .setSmallIcon(android.R.drawable.stat_notify_chat)
            .setAutoCancel(true)
            .setContentIntent(pending)
            .build()
        mgr.notify(nextId.incrementAndGet(), notification)
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val mgr = context.getSystemService(NotificationManager::class.java) ?: return
        if (mgr.getNotificationChannel(CHANNEL_ID) == null) {
            mgr.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    "Pipeline & Agent Results",
                    NotificationManager.IMPORTANCE_HIGH
                ).apply {
                    description = "Notifications when Plan Mode, Debug Pipeline, or remote daemon callbacks finish"
                }
            )
        }
    }
}
