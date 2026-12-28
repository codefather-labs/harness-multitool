package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import java.io.File
import java.util.Base64

/**
 * Persists embedded Linux state to Android's persistent app storage across app restarts
 * and APK updates:
 *  1. `auth-configs.tar.gz` (tiny, <500 KB, fast <300ms): OAuth credentials & CLI configs
 *     (`~/.gemini` auth/settings, `~/.config`, `~/.claude`, `~/.codex`, `~/.opencode`, `~/.bashrc`).
 *  2. `home-bins.tar.gz` (streamed over loopback HTTP `PUT/GET /persist/` with zero base64/JS OOM):
 *     installed CLI binaries (`~/.local/bin`, `~/.local/share/antigravity-cli`, `~/.local/share/harness-multitool`).
 *  3. `workspace.tar.gz` (streamed over loopback HTTP): `/workspace` project files.
 */
class WorkspaceSyncManager(
    private val linux: LinuxCommandExecutor,
    private val hostArchiveFile: File,
    private val persistBaseUrlProvider: () -> String? = { null }
) {
    private val persistDir: File
        get() = File(hostArchiveFile.parentFile ?: File("."), "persist")

    suspend fun saveWorkspace(): Boolean {
        val authOk = saveAuthConfigs()
        val wsOk = saveViaHttpOrBase64(
            archiveName = "workspace.tar.gz",
            tarCommand = "mkdir -p \"\$HOME/workspace\" && tar -czf - -C \"\$HOME/workspace\" . 2>/dev/null",
            fallbackFile = hostArchiveFile,
            timeoutMs = 30_000L
        )
        saveHomeBinaries()
        return authOk || wsOk
    }

    suspend fun restoreWorkspace(): Boolean {
        val authOk = restoreAuthConfigs()
        val binOk = restoreHomeBinaries()
        val wsOk = restoreViaHttpOrBase64(
            archiveName = "workspace.tar.gz",
            extractCommand = "mkdir -p \"\$HOME/workspace\" && tar -xzf - -C \"\$HOME/workspace\" 2>/dev/null || true",
            fallbackFile = hostArchiveFile,
            timeoutMs = 30_000L
        )
        return authOk || binOk || wsOk
    }

    /**
     * Fast (<300ms) lightweight persistence of OAuth credentials and CLI config files,
     * excluding large binaries, caches, and logs so auth never times out or OOMs.
     */
    suspend fun saveAuthConfigs(): Boolean {
        val tarCmd =
            "mkdir -p \"\$HOME/.config\" \"\$HOME/.gemini\" && " +
                "tar -czf - " +
                "--exclude='*.log' " +
                "--exclude='*/cache/*' " +
                "--exclude='*/crashes/*' " +
                "--exclude='*/log/*' " +
                "--exclude='*/bin/*' " +
                "--exclude='*/updater/*' " +
                "--exclude='*/media_cas/*' " +
                "--exclude='*/brain/*' " +
                "--exclude='*/annotations/*' " +
                "--exclude='*/conversation_summaries.db*' " +
                "-C \"\$HOME\" " +
                "\$(for d in .config .gemini .claude .codex .opencode .bashrc; do [ -e \"\$HOME/\$d\" ] && printf '%s ' \"\$d\"; done) " +
                "2>/dev/null"
        return saveViaHttpOrBase64(
            archiveName = "auth-configs.tar.gz",
            tarCommand = tarCmd,
            fallbackFile = File(persistDir, "auth-configs.tar.gz"),
            timeoutMs = 20_000L
        )
    }

    suspend fun restoreAuthConfigs(): Boolean = restoreViaHttpOrBase64(
        archiveName = "auth-configs.tar.gz",
        extractCommand = "tar -xzf - -C \"\$HOME\" 2>/dev/null || true",
        fallbackFile = File(persistDir, "auth-configs.tar.gz"),
        timeoutMs = 20_000L
    )

    /**
     * Streams `~/.local/bin`, `~/.local/lib` (global npm provider CLIs: claude, codex, opencode, gemini),
     * `~/.local/share/antigravity-cli`, `~/.local/share/opencode`, and `~/.local/share/harness-multitool`
     * as an **uncompressed** tar (`home-bins.tar`) over Android loopback HTTP (`/persist/home-bins.tar`).
     * Uncompressed tar avoids multi-minute gzip CPU stalls on large ELF binaries like `agy` (~45 MB on arm64)
     * and excludes `multitool` (already cached in `persist/multitool-aarch64.tar.gz`) and `*.old`.
     */
    suspend fun saveHomeBinaries(): Boolean {
        val baseUrl = persistBaseUrlProvider() ?: return false
        val url = "$baseUrl/persist/home-bins.tar"
        val cmd =
            "if [ -d \"\$HOME/.local/bin\" ] || [ -d \"\$HOME/.local/lib\" ] || [ -d \"\$HOME/.local/share/harness-multitool\" ]; then " +
                "tar -cf /tmp/home-bins.tar " +
                "--exclude='*.log' " +
                "--exclude='*.old' " +
                "--exclude='.local/bin/multitool' " +
                "--exclude='*/.cache/*' " +
                "-C \"\$HOME\" " +
                "\$(for d in .local/bin .local/lib .local/share/harness-multitool .local/share/antigravity-cli .local/share/opencode .local/share/node; do [ -e \"\$HOME/\$d\" ] && printf '%s ' \"\$d\"; done) " +
                "2>/dev/null; " +
                "rc=0; [ -s /tmp/home-bins.tar ] && curl -fsS -X PUT -H 'Expect:' -T /tmp/home-bins.tar ${LinuxToolExecutor.shellQuote(url)} >/dev/null || rc=1; " +
                "rm -f /tmp/home-bins.tar; exit \$rc; " +
                "fi"
        return linux.exec(cmd, timeoutMs = 120_000L).isSuccess
    }

    suspend fun restoreHomeBinaries(): Boolean {
        val baseUrl = persistBaseUrlProvider() ?: return false
        val rawTar = File(persistDir, "home-bins.tar")
        val gzTar = File(persistDir, "home-bins.tar.gz")
        val (name, tarFlag) = when {
            rawTar.isFile && rawTar.length() > 0L -> "home-bins.tar" to "-xf"
            gzTar.isFile && gzTar.length() > 0L -> "home-bins.tar.gz" to "-xzf"
            else -> return false
        }
        val url = "$baseUrl/persist/$name"
        val cmd = "mkdir -p \"\$HOME/.local/bin\" \"\$HOME/.local/lib\" && curl -fsS ${LinuxToolExecutor.shellQuote(url)} | tar $tarFlag - -C \"\$HOME\" 2>/dev/null || true"
        return linux.exec(cmd, timeoutMs = 120_000L).isSuccess
    }

    private suspend fun saveViaHttpOrBase64(
        archiveName: String,
        tarCommand: String,
        fallbackFile: File,
        timeoutMs: Long
    ): Boolean {
        val baseUrl = persistBaseUrlProvider()
        if (!baseUrl.isNullOrBlank()) {
            val url = "$baseUrl/persist/$archiveName"
            val httpCmd = "($tarCommand) | curl -fsS -X PUT -H 'Expect:' --data-binary @- ${LinuxToolExecutor.shellQuote(url)} >/dev/null"
            if (linux.exec(httpCmd, timeoutMs = timeoutMs).isSuccess) {
                return true
            }
        }
        // Fallback to base64 over exec for unit tests / environments without loopback HTTP
        val res = linux.exec("($tarCommand) | base64 | tr -d '\\n'", timeoutMs = timeoutMs)
        if (!res.isSuccess || res.stdout.isBlank()) return false
        return runCatching {
            val bytes = Base64.getDecoder().decode(res.stdout.trim())
            fallbackFile.parentFile?.mkdirs()
            fallbackFile.writeBytes(bytes)
            true
        }.getOrDefault(false)
    }

    private suspend fun restoreViaHttpOrBase64(
        archiveName: String,
        extractCommand: String,
        fallbackFile: File,
        timeoutMs: Long
    ): Boolean {
        val baseUrl = persistBaseUrlProvider()
        val persistedHttpFile = File(persistDir, archiveName)
        if (!baseUrl.isNullOrBlank() && persistedHttpFile.isFile && persistedHttpFile.length() > 0L) {
            val url = "$baseUrl/persist/$archiveName"
            val httpCmd = "curl -fsS ${LinuxToolExecutor.shellQuote(url)} | ($extractCommand)"
            if (linux.exec(httpCmd, timeoutMs = timeoutMs).isSuccess) {
                return true
            }
        }
        if (!fallbackFile.isFile || fallbackFile.length() == 0L) {
            if (archiveName == "workspace.tar.gz") {
                linux.exec("mkdir -p \"\$HOME/workspace\"", timeoutMs = 10_000L)
            }
            return false
        }
        val b64 = Base64.getEncoder().encodeToString(fallbackFile.readBytes())
        val cmd = "printf %s ${LinuxToolExecutor.shellQuote(b64)} | base64 -d | ($extractCommand)"
        return linux.exec(cmd, timeoutMs = timeoutMs).isSuccess
    }
}
