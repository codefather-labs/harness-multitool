package dev.ultimatool.android

import android.app.Application
import dev.ultimatool.android.debug.AppCrashMonitor

class UltimatoolApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        AppCrashMonitor.install(this)
    }
}
