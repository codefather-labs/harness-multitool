package dev.ultimatool.android.debug

import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID
import kotlin.concurrent.thread

object DebugCallbackClient {
    @Volatile
    var runtimeCallbackUrl: String? = null

    fun resolveUrl(): String? {
        return runtimeCallbackUrl
            ?: System.getProperty("MULTITOOL_CALLBACK_URL")
            ?: System.getenv("MULTITOOL_CALLBACK_URL")
    }

    fun emitAsync(label: String, text: String, urlOverride: String? = null) {
        val target = urlOverride ?: resolveUrl() ?: return
        thread(name = "debug-callback-$label", isDaemon = true) {
            try {
                emit(label, text, target)
            } catch (_: Throwable) {
                // never crash app if debug harness is unreachable
            }
        }
    }

    fun emit(label: String, text: String, urlOverride: String? = null): Boolean {
        val target = urlOverride ?: resolveUrl() ?: return false
        val conn = (URL(target).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 5000
            readTimeout = 5000
            setRequestProperty("Content-Type", "application/json")
        }
        val escapedLabel = jsonEscape(label)
        val escapedText = jsonEscape(text)
        val payload = """{"uuid":"${UUID.randomUUID()}","type":"notification","label":$escapedLabel,"text":$escapedText}"""
        return try {
            conn.outputStream.use { it.write(payload.toByteArray(Charsets.UTF_8)) }
            conn.responseCode in 200..299
        } finally {
            conn.disconnect()
        }
    }

    fun jsonEscape(value: String): String {
        val sb = StringBuilder(value.length + 2)
        sb.append('"')
        for (ch in value) {
            when (ch) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\b' -> sb.append("\\b")
                '\u000C' -> sb.append("\\f")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                else -> {
                    if (ch.code < 0x20) {
                        sb.append(String.format("\\u%04x", ch.code))
                    } else {
                        sb.append(ch)
                    }
                }
            }
        }
        sb.append('"')
        return sb.toString()
    }
}
