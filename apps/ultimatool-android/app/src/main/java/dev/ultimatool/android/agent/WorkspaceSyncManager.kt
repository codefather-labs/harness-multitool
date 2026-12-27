package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import java.io.File
import java.util.Base64

/**
 * Persists the embedded Linux `/workspace` directory and user CLI state
 * (`$HOME/.local`, `$HOME/.config`, `$HOME/.gemini`) to Android's private app storage
 * so user projects, installed CLIs (e.g. `agy`), and OAuth credentials survive app restarts.
 */
class WorkspaceSyncManager(
    private val linux: LinuxCommandExecutor,
    private val hostArchiveFile: File
) {
    private val homeStateArchiveFile: File
        get() = File(hostArchiveFile.parentFile, "home-state.tar.gz")

    suspend fun saveWorkspace(): Boolean {
        val wsOk = saveDirToFile("/workspace", hostArchiveFile)
        saveHomeState()
        return wsOk
    }

    suspend fun restoreWorkspace(): Boolean {
        val wsOk = restoreFileToDir(hostArchiveFile, "/workspace")
        restoreHomeState()
        return wsOk
    }

    suspend fun saveHomeState(): Boolean {
        val res = linux.exec(
            "mkdir -p \"\$HOME/.local\" \"\$HOME/.config\" \"\$HOME/.gemini\" && " +
                "tar -czf - -C \"\$HOME\" .local .config .gemini 2>/dev/null | base64 | tr -d '\\n'",
            timeoutMs = 25_000L
        )
        if (!res.isSuccess || res.stdout.isBlank()) return false
        return runCatching {
            val bytes = Base64.getDecoder().decode(res.stdout.trim())
            homeStateArchiveFile.parentFile?.mkdirs()
            homeStateArchiveFile.writeBytes(bytes)
            true
        }.getOrDefault(false)
    }

    suspend fun restoreHomeState(): Boolean {
        val f = homeStateArchiveFile
        if (!f.isFile || f.length() == 0L) return false
        val b64 = Base64.getEncoder().encodeToString(f.readBytes())
        val cmd = "mkdir -p \"\$HOME/.local/bin\" \"\$HOME/.config\" \"\$HOME/.gemini\" && " +
            "printf %s ${LinuxToolExecutor.shellQuote(b64)} | base64 -d | tar -xzf - -C \"\$HOME\" 2>/dev/null || true"
        return linux.exec(cmd, timeoutMs = 25_000L).isSuccess
    }

    private suspend fun saveDirToFile(guestDir: String, target: File): Boolean {
        val res = linux.exec(
            "mkdir -p $guestDir && tar -czf - -C $guestDir . 2>/dev/null | base64 | tr -d '\\n'",
            timeoutMs = 20_000L
        )
        if (!res.isSuccess || res.stdout.isBlank()) return false
        return runCatching {
            val bytes = Base64.getDecoder().decode(res.stdout.trim())
            target.parentFile?.mkdirs()
            target.writeBytes(bytes)
            true
        }.getOrDefault(false)
    }

    private suspend fun restoreFileToDir(source: File, guestDir: String): Boolean {
        if (!source.isFile || source.length() == 0L) {
            linux.exec("mkdir -p $guestDir", timeoutMs = 10_000L)
            return false
        }
        val b64 = Base64.getEncoder().encodeToString(source.readBytes())
        val cmd = "mkdir -p $guestDir && printf %s ${LinuxToolExecutor.shellQuote(b64)} | base64 -d | tar -xzf - -C $guestDir"
        val res = linux.exec(cmd, timeoutMs = 20_000L)
        return res.isSuccess
    }
}
