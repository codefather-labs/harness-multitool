package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import java.io.File
import java.util.Base64

/**
 * Persists the embedded Linux `/workspace` directory to Android's private app storage
 * (`context.filesDir/workspace.tar.gz`) and restores it on subsequent boots so user files
 * and agent projects survive app restarts.
 */
class WorkspaceSyncManager(
    private val linux: LinuxCommandExecutor,
    private val hostArchiveFile: File
) {
    suspend fun saveWorkspace(): Boolean {
        val res = linux.exec(
            "mkdir -p /workspace && tar -czf - -C /workspace . 2>/dev/null | base64 | tr -d '\\n'",
            timeoutMs = 20_000L
        )
        if (!res.isSuccess || res.stdout.isBlank()) return false
        return runCatching {
            val bytes = Base64.getDecoder().decode(res.stdout.trim())
            hostArchiveFile.parentFile?.mkdirs()
            hostArchiveFile.writeBytes(bytes)
            true
        }.getOrDefault(false)
    }

    suspend fun restoreWorkspace(): Boolean {
        if (!hostArchiveFile.isFile || hostArchiveFile.length() == 0L) {
            linux.exec("mkdir -p /workspace", timeoutMs = 10_000L)
            return false
        }
        val b64 = Base64.getEncoder().encodeToString(hostArchiveFile.readBytes())
        val cmd = "mkdir -p /workspace && printf %s ${LinuxToolExecutor.shellQuote(b64)} | base64 -d | tar -xzf - -C /workspace"
        val res = linux.exec(cmd, timeoutMs = 20_000L)
        return res.isSuccess
    }
}
