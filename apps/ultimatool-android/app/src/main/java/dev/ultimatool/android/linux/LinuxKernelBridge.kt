package dev.ultimatool.android.linux

import android.webkit.JavascriptInterface
import dev.ultimatool.android.debug.DebugCallbackClient
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import java.io.InputStream
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

data class LinuxRuntimeState(
    val status: String = "idle",
    val detail: String = "LINUX 7.3+ • ALPINE",
    val distroId: String = "alpine",
    val supportJson: String? = null,
    val lastImportedGuestPath: String? = null,
    val telemetryJson: String? = null,
    val directoryJson: String? = null,
    val filePreviewJson: String? = null,
    val lastDetectedUrl: String? = null
)

data class LinuxExecResult(
    val reqId: String,
    val stdout: String,
    val stderr: String,
    val exitCode: Int,
    val error: String? = null
) {
    val isSuccess: Boolean get() = error == null && exitCode == 0
}

interface JsDispatcher {
    fun evaluateJs(script: String)
}

interface LinuxCommandExecutor {
    suspend fun exec(command: String, timeoutMs: Long = 30_000L): LinuxExecResult
}

class LinuxKernelBridgeCore(
    private val dispatcher: JsDispatcher,
    private val onStateUpdated: (LinuxRuntimeState) -> Unit = {},
    private val onOpenUrlRequested: (String) -> Unit = {},
    private val callbackEmitter: (String, String) -> Unit = { label, text ->
        DebugCallbackClient.emitAsync(label, text)
    }
) : LinuxCommandExecutor {
    companion object {
        const val MAX_IMPORT_BYTES = 16 * 1024 * 1024
    }

    @Volatile
    var state: LinuxRuntimeState = LinuxRuntimeState()
        private set

    private val logs = mutableListOf<String>()
    private val pendingExecs = ConcurrentHashMap<String, CompletableDeferred<LinuxExecResult>>()

    fun getLogs(): List<String> = synchronized(logs) { logs.toList() }

    fun onWebViewReady(url: String) {
        callbackEmitter("android:webview-ready", "WebView loaded $url")
    }

    fun onStateChanged(newStatus: String, detail: String) {
        val normalized = newStatus.trim().ifEmpty { "unknown" }
        val updated = state.copy(
            status = normalized,
            detail = detail.ifBlank { state.detail }
        )
        state = updated
        onStateUpdated(updated)
        if (normalized == "running") {
            callbackEmitter("android:unkernel-booted", "Ultimatool Linux running: ${updated.detail}")
        }
    }

    fun onSupportReport(reportJson: String) {
        val updated = state.copy(supportJson = reportJson)
        state = updated
        onStateUpdated(updated)
    }

    fun onRuntimeLog(message: String) {
        synchronized(logs) {
            if (logs.size >= 200) logs.removeAt(0)
            logs.add(message)
        }
        if (message.contains("error", ignoreCase = true) || message.contains("failed", ignoreCase = true)) {
            callbackEmitter("app:webview-error", message)
        }
    }

    fun onDesktopTelemetry(telemetryJson: String) {
        val updated = state.copy(telemetryJson = telemetryJson)
        state = updated
        onStateUpdated(updated)
    }

    fun onDirectoryListing(listingJson: String) {
        val updated = state.copy(directoryJson = listingJson)
        state = updated
        onStateUpdated(updated)
    }

    fun onFileContent(payloadJson: String) {
        val updated = state.copy(filePreviewJson = payloadJson)
        state = updated
        onStateUpdated(updated)
    }

    fun onTerminalUrl(url: String) {
        val cleaned = url.trim()
        if (!cleaned.startsWith("http://") && !cleaned.startsWith("https://")) return
        val updated = state.copy(lastDetectedUrl = cleaned)
        state = updated
        onStateUpdated(updated)
    }

    fun dismissDetectedUrl() {
        if (state.lastDetectedUrl == null) return
        val updated = state.copy(lastDetectedUrl = null)
        state = updated
        onStateUpdated(updated)
    }

    fun onOpenUrl(url: String) {
        val cleaned = url.trim()
        if (!cleaned.startsWith("http://") && !cleaned.startsWith("https://")) return
        onTerminalUrl(cleaned)
        onOpenUrlRequested(cleaned)
    }

    /**
     * Executes a shell command inside the embedded Linux kernel using non-PTY `kernel.exec()`,
     * running cleanly in parallel with the user's interactive xterm.js session.
     */
    override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
        val reqId = "exec-${UUID.randomUUID()}"
        val deferred = CompletableDeferred<LinuxExecResult>()
        pendingExecs[reqId] = deferred
        val escapedId = DebugCallbackClient.jsonEscape(reqId)
        val escapedCmd = DebugCallbackClient.jsonEscape(command)
        dispatcher.evaluateJs(
            "window.ultimatoolLinux && window.ultimatoolLinux.exec($escapedId, $escapedCmd, $timeoutMs);"
        )
        return try {
            withTimeout(timeoutMs + 2_000L) {
                deferred.await()
            }
        } catch (t: Throwable) {
            pendingExecs.remove(reqId)
            LinuxExecResult(
                reqId = reqId,
                stdout = "",
                stderr = "",
                exitCode = -1,
                error = "Command timed out or failed: ${t.message ?: t::class.java.simpleName}"
            )
        }
    }

    fun onExecResult(resultJson: String) {
        try {
            val obj = JSONObject(resultJson)
            val reqId = obj.optString("reqId", "")
            val result = LinuxExecResult(
                reqId = reqId,
                stdout = obj.optString("stdout", ""),
                stderr = obj.optString("stderr", ""),
                exitCode = obj.optInt("exitCode", -1),
                error = if (obj.isNull("error")) null else obj.optString("error", "").ifEmpty { null }
            )
            pendingExecs.remove(reqId)?.complete(result)
        } catch (t: Throwable) {
            onRuntimeLog("Failed to parse exec result: ${t.message}")
        }
    }

    fun sendTerminalInput(sequence: String) {
        if (sequence.isEmpty()) return
        val escaped = DebugCallbackClient.jsonEscape(sequence)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.sendInput($escaped);")
    }

    fun setDistroId(distroId: String) {
        val updated = state.copy(distroId = distroId)
        state = updated
        onStateUpdated(updated)
    }

    fun bootDistro(distroId: String, distroUrl: String?, distroName: String) {
        val updated = state.copy(distroId = distroId)
        state = updated
        onStateUpdated(updated)
        val urlArg = if (distroUrl == null) "undefined" else DebugCallbackClient.jsonEscape(distroUrl)
        val nameArg = DebugCallbackClient.jsonEscape(distroName)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.reset($urlArg, $nameArg);")
    }

    fun resetSandbox() {
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.reset();")
    }

    fun syncDisk() {
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.sync && window.ultimatoolLinux.sync();")
    }

    fun installDevTools(mode: String = "auto") {
        val modeArg = DebugCallbackClient.jsonEscape(mode)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.installDevTools($modeArg);")
    }

    fun installMultitool() {
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.installMultitool();")
    }

    fun installCompilersSuite(mode: String = "auto") {
        val modeArg = DebugCallbackClient.jsonEscape(mode)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.installCompilersSuite($modeArg);")
    }

    fun requestTelemetry() {
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.requestTelemetry();")
    }

    fun requestDirectory(path: String) {
        val escaped = DebugCallbackClient.jsonEscape(path)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.requestDirectory($escaped);")
    }

    fun requestReadFile(path: String) {
        val escaped = DebugCallbackClient.jsonEscape(path)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.requestReadFile($escaped);")
    }

    fun importBytes(rawFileName: String, bytes: ByteArray): String {
        val safeName = sanitizeFileName(rawFileName)
        require(bytes.size <= MAX_IMPORT_BYTES) {
            "File exceeds max import size of $MAX_IMPORT_BYTES bytes"
        }
        val base64 = Base64.getEncoder().encodeToString(bytes)
        val escapedName = DebugCallbackClient.jsonEscape(safeName)
        val escapedB64 = DebugCallbackClient.jsonEscape(base64)
        dispatcher.evaluateJs("window.ultimatoolLinux && window.ultimatoolLinux.importFile($escapedName, $escapedB64);")
        val guestPath = "/shared/$safeName"
        val updated = state.copy(lastImportedGuestPath = guestPath)
        state = updated
        onStateUpdated(updated)
        return guestPath
    }

    fun importStream(rawFileName: String, input: InputStream): String {
        val bytes = input.readNBytes(MAX_IMPORT_BYTES + 1)
        return importBytes(rawFileName, bytes)
    }

    fun sanitizeFileName(rawName: String): String {
        val leaf = rawName.replace('\\', '/').substringAfterLast('/').trim()
        require(leaf.isNotEmpty() && leaf != "." && leaf != "..") {
            "Invalid file name: $rawName"
        }
        require(leaf.none { it.code < 0x20 || it == '\u007F' }) {
            "File name contains control characters"
        }
        return leaf
    }
}

class LinuxJavascriptInterface(
    private val core: LinuxKernelBridgeCore
) {
    @JavascriptInterface
    fun onStateChanged(state: String, detail: String) = core.onStateChanged(state, detail)

    @JavascriptInterface
    fun onSupportReport(reportJson: String) = core.onSupportReport(reportJson)

    @JavascriptInterface
    fun onRuntimeLog(message: String) = core.onRuntimeLog(message)

    @JavascriptInterface
    fun onDesktopTelemetry(telemetryJson: String) = core.onDesktopTelemetry(telemetryJson)

    @JavascriptInterface
    fun onDirectoryListing(listingJson: String) = core.onDirectoryListing(listingJson)

    @JavascriptInterface
    fun onFileContent(payloadJson: String) = core.onFileContent(payloadJson)

    @JavascriptInterface
    fun onExecResult(resultJson: String) = core.onExecResult(resultJson)

    @JavascriptInterface
    fun onToolkitInstalled(summary: String) = core.onRuntimeLog("Toolkit installed: $summary")

    @JavascriptInterface
    fun onMultitoolInstalled(summary: String) = core.onRuntimeLog("Multitool installed: $summary")

    @JavascriptInterface
    fun onCompilersVerified(summary: String) = core.onRuntimeLog("Compilers verified: $summary")

    @JavascriptInterface
    fun onTerminalUrl(url: String) = core.onTerminalUrl(url)

    @JavascriptInterface
    fun onOpenUrl(url: String) = core.onOpenUrl(url)
}
