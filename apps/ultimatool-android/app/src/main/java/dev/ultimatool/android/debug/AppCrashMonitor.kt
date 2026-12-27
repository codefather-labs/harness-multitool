package dev.ultimatool.android.debug

import android.app.Activity
import android.app.Application
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.os.Process
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

object AppCrashMonitor {
    private const val PREFS_NAME = "linuxbox_debug_prefs"
    private const val KEY_CALLBACK_URL = "debug_callback_url"

    private val installed = AtomicBoolean(false)

    fun persistCallbackUrl(context: Context, url: String) {
        DebugCallbackClient.runtimeCallbackUrl = url
        try {
            context.applicationContext
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putString(KEY_CALLBACK_URL, url)
                .apply()
        } catch (_: Throwable) {
        }
    }

    fun restoreCallbackUrl(context: Context): String? {
        return try {
            val saved = context.applicationContext
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .getString(KEY_CALLBACK_URL, null)
                ?.takeIf { it.isNotBlank() }
            if (saved != null && DebugCallbackClient.runtimeCallbackUrl == null) {
                DebugCallbackClient.runtimeCallbackUrl = saved
            }
            saved
        } catch (_: Throwable) {
            null
        }
    }

    fun formatCrashSummary(
        threadName: String,
        throwable: Throwable,
        maxFrames: Int = 6
    ): String {
        val frames = throwable.stackTrace
            .take(maxFrames)
            .joinToString(" <- ") { "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}" }
        val msg = throwable.message?.take(200) ?: "no message"
        return "FATAL on thread '$threadName': ${throwable.javaClass.name}: $msg | $frames"
    }

    fun shouldReportMemoryTrim(level: Int): String? {
        return when (level) {
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW -> "RUNNING_LOW"
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL -> "RUNNING_CRITICAL"
            ComponentCallbacks2.TRIM_MEMORY_COMPLETE -> "COMPLETE"
            else -> null
        }
    }

    fun emitCrashBlocking(
        threadName: String,
        throwable: Throwable,
        timeoutMs: Long = 2000L,
        emitter: (String, String) -> Unit = { label, text -> DebugCallbackClient.emit(label, text) }
    ): String {
        val summary = formatCrashSummary(threadName, throwable)
        val worker = thread(name = "linuxbox-crash-flush", isDaemon = true) {
            try {
                emitter("app:crash", summary)
            } catch (_: Throwable) {
            }
        }
        try {
            worker.join(timeoutMs)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        return summary
    }

    fun reportProcessStarted(
        pid: Int,
        model: String,
        sdkInt: Int,
        maxHeapMb: Long,
        emitter: (String, String) -> Unit = { label, text -> DebugCallbackClient.emitAsync(label, text) }
    ) {
        emitter(
            "app:process-started",
            "Process pid=$pid started on $model (API $sdkInt, maxHeap=${maxHeapMb}MB)"
        )
    }

    fun reportActivityResumed(
        activityName: String,
        emitter: (String, String) -> Unit = { label, text -> DebugCallbackClient.emitAsync(label, text) }
    ) {
        emitter("app:activity-resumed", "Activity resumed: $activityName")
    }

    fun reportMemoryTrim(
        level: Int,
        emitter: (String, String) -> Unit = { label, text -> DebugCallbackClient.emitAsync(label, text) }
    ): Boolean {
        val severity = shouldReportMemoryTrim(level) ?: return false
        emitter("app:memory-trim", "Memory pressure warning: $severity (level=$level)")
        return true
    }

    fun reportWebViewCrash(
        didCrash: Boolean,
        rendererPriorityAtExit: Int,
        emitter: (String, String) -> Unit = { label, text -> DebugCallbackClient.emitAsync(label, text) }
    ) {
        emitter(
            "app:webview-crash",
            "WebView render process gone (didCrash=$didCrash, priority=$rendererPriorityAtExit)"
        )
    }

    fun install(app: Application) {
        if (!installed.compareAndSet(false, true)) return
        restoreCallbackUrl(app)

        val maxHeapMb = Runtime.getRuntime().maxMemory() / (1024L * 1024L)
        reportProcessStarted(
            pid = Process.myPid(),
            model = Build.MODEL ?: "unknown",
            sdkInt = Build.VERSION.SDK_INT,
            maxHeapMb = maxHeapMb
        )

        val previousHandler = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            emitCrashBlocking(thread.name, throwable)
            previousHandler?.uncaughtException(thread, throwable)
        }

        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityStarted(activity: Activity) {}
            override fun onActivityResumed(activity: Activity) {
                reportActivityResumed(activity.javaClass.simpleName)
            }
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivityStopped(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })

        app.registerComponentCallbacks(object : ComponentCallbacks2 {
            override fun onConfigurationChanged(newConfig: Configuration) {}
            @Deprecated("Deprecated in Java")
            override fun onLowMemory() {
                reportMemoryTrim(ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL)
            }
            override fun onTrimMemory(level: Int) {
                reportMemoryTrim(level)
            }
        })
    }
}
