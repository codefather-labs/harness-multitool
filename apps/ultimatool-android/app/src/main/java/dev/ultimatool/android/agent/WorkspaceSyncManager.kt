package dev.ultimatool.android.agent

import android.util.Log
import dev.ultimatool.android.linux.LinuxCommandExecutor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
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
    private val homeBinsMutex = Mutex()
    private var lastSavedAgySize: Long = -1L
    private var lastSavedBinsFingerprint: String? = null

    suspend fun saveWorkspace(): Boolean {
        val authOk = saveAuthConfigs()
        val dataOk = saveHarnessData()
        val wsOk = saveViaHttpOrBase64(
            archiveName = "workspace.tar.gz",
            tarCommand = "mkdir -p \"\$HOME/workspace\" && tar -czf - -C \"\$HOME/workspace\" . 2>/dev/null",
            fallbackFile = hostArchiveFile,
            timeoutMs = 30_000L
        )
        saveHomeBinaries()
        return authOk || dataOk || wsOk
    }

    suspend fun restoreWorkspace(): Boolean {
        val authOk = restoreAuthConfigs()
        val dataOk = restoreHarnessData()
        val binOk = restoreHomeBinaries()
        val wsOk = restoreViaHttpOrBase64(
            archiveName = "workspace.tar.gz",
            extractCommand = "mkdir -p \"\$HOME/workspace\" && tar -xzf - -C \"\$HOME/workspace\" 2>/dev/null || true",
            fallbackFile = hostArchiveFile,
            timeoutMs = 30_000L
        )
        return authOk || dataOk || binOk || wsOk
    }

    /**
     * Fast (<300ms) dedicated persistence of `~/.local/share/harness-multitool` (all Rust daemon
     * conversations, `.jsonl` transcripts, journal, mind maps, flowcharts) so chats ALWAYS survive
     * app restarts and APK updates without re-uploading 120 MB of CLI binaries.
     */
    suspend fun saveHarnessData(): Boolean {
        val tarCmd =
            "if [ -d \"\$HOME/.local/share/harness-multitool\" ]; then " +
                "tar -czf - --exclude='*.log' --exclude='*.lock' --exclude='*.sock' " +
                "-C \"\$HOME\" .local/share/harness-multitool 2>/dev/null; " +
                "fi"
        return saveViaHttpOrBase64(
            archiveName = "harness-data.tar.gz",
            tarCommand = tarCmd,
            fallbackFile = File(persistDir, "harness-data.tar.gz"),
            timeoutMs = 20_000L
        )
    }

    suspend fun restoreHarnessData(): Boolean = restoreViaHttpOrBase64(
        archiveName = "harness-data.tar.gz",
        extractCommand = "mkdir -p \"\$HOME/.local/share\" && tar -xzf - -C \"\$HOME\" 2>/dev/null || true",
        fallbackFile = File(persistDir, "harness-data.tar.gz"),
        timeoutMs = 20_000L
    )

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
     * Persists `~/.local/bin/agy` (~350 MB standalone binary) ONCE directly via zero-copy `curl -T`
     * (no `/tmp` duplication), and persists the remaining `~/.local/bin`, `~/.local/lib` (global npm
     * provider CLIs: claude, codex, opencode, gemini), `~/.local/share/antigravity-cli`,
     * `~/.local/share/opencode`, and `~/.local/share/harness-multitool` as an uncompressed tar
     * (`home-bins.tar`) — ONLY when changed, serialized under `homeBinsMutex`.
     */
    suspend fun saveHomeBinaries(force: Boolean = false): Boolean = homeBinsMutex.withLock {
        val baseUrl = persistBaseUrlProvider() ?: return@withLock false
        val agyOk = saveAgyBinaryLocked(baseUrl, force)
        val tarOk = saveOtherBinsTarLocked(baseUrl, force)
        agyOk || tarOk
    }

    private suspend fun saveAgyBinaryLocked(baseUrl: String, force: Boolean): Boolean {
        val sizeRes = linux.exec(
            "if [ -f \"\$HOME/.local/bin/agy\" ]; then stat -c %s \"\$HOME/.local/bin/agy\" 2>/dev/null || wc -c < \"\$HOME/.local/bin/agy\"; fi",
            timeoutMs = 8_000L
        )
        val guestSize = sizeRes.stdout.trim().toLongOrNull() ?: return false
        if (guestSize < 1_000_000L) return false
        val hostFile = File(persistDir, "agy-bin")
        if (!force && hostFile.isFile && hostFile.length() == guestSize) {
            lastSavedAgySize = guestSize
            return true
        }
        val url = "$baseUrl/persist/agy-bin"
        val res = linux.exec(
            "curl -fsS -X PUT -H 'Expect:' -T \"\$HOME/.local/bin/agy\" ${LinuxToolExecutor.shellQuote(url)} >/dev/null",
            timeoutMs = 180_000L
        )
        val savedSize = hostFile.takeIf { it.isFile }?.length() ?: 0L
        val ok = res.isSuccess && savedSize == guestSize
        if (ok) lastSavedAgySize = guestSize
        runCatching {
            Log.i("UltimatoolSync", "saveAgyBinary ok=$ok code=${res.exitCode} guest=$guestSize host=$savedSize err=${res.stderr.take(200)}")
        }
        return ok
    }

    private suspend fun saveOtherBinsTarLocked(baseUrl: String, force: Boolean): Boolean {
        val fpRes = linux.exec(
            "ls -la \"\$HOME/.local/bin\" \"\$HOME/.local/lib/node_modules\" 2>/dev/null | cksum",
            timeoutMs = 8_000L
        )
        val fp = fpRes.stdout.trim()
        val hostTar = File(persistDir, "home-bins.tar")
        if (!force && fp.isNotEmpty() && fp == lastSavedBinsFingerprint && hostTar.isFile && hostTar.length() > 0L) {
            return true
        }
        val url = "$baseUrl/persist/home-bins.tar"
        val cmd =
            "if [ -d \"\$HOME/.local/bin\" ] || [ -d \"\$HOME/.local/lib\" ] || [ -d \"\$HOME/.local/share/harness-multitool\" ]; then " +
                "tmpf=\"/tmp/home-bins.\$\$.tar\"; " +
                "tar -cf \"\$tmpf\" " +
                "--exclude='*.log' " +
                "--exclude='*.old' " +
                "--exclude='.local/bin/multitool' " +
                "--exclude='.local/bin/agy' " +
                "--exclude='*/.cache/*' " +
                "-C \"\$HOME\" " +
                "\$(for d in .local/bin .local/lib .local/share/antigravity-cli .local/share/opencode; do [ -e \"\$HOME/\$d\" ] && printf '%s ' \"\$d\"; done) " +
                "2>/dev/null; " +
                "rc=0; [ -s \"\$tmpf\" ] && curl -fsS -X PUT -H 'Expect:' -T \"\$tmpf\" ${LinuxToolExecutor.shellQuote(url)} >/dev/null || rc=1; " +
                "rm -f \"\$tmpf\"; exit \$rc; " +
                "fi"
        val res = linux.exec(cmd, timeoutMs = 120_000L)
        val savedSize = hostTar.takeIf { it.isFile }?.length() ?: 0L
        if (res.isSuccess && savedSize > 0L && fp.isNotEmpty()) {
            lastSavedBinsFingerprint = fp
        }
        runCatching { Log.i("UltimatoolSync", "saveHomeBinaries ok=${res.isSuccess} code=${res.exitCode} size=$savedSize err=${res.stderr.take(200)}") }
        return res.isSuccess
    }

    suspend fun restoreHomeBinaries(): Boolean = homeBinsMutex.withLock {
        val baseUrl = persistBaseUrlProvider() ?: return@withLock false
        var restoredAny = false

        // 1. Restore standalone agy binary directly (zero tar overhead, atomic mv)
        val agyFile = File(persistDir, "agy-bin")
        if (agyFile.isFile && agyFile.length() > 1_000_000L) {
            val expectedSize = agyFile.length()
            val url = "$baseUrl/persist/agy-bin"
            val cmd =
                "mkdir -p \"\$HOME/.local/bin\" && " +
                    "if [ \"\$(stat -c %s \"\$HOME/.local/bin/agy\" 2>/dev/null || echo 0)\" != \"$expectedSize\" ]; then " +
                    "curl -fsS ${LinuxToolExecutor.shellQuote(url)} -o \"\$HOME/.local/bin/agy.tmp\" && " +
                    "chmod +x \"\$HOME/.local/bin/agy.tmp\" && " +
                    "mv -f \"\$HOME/.local/bin/agy.tmp\" \"\$HOME/.local/bin/agy\"; " +
                    "fi"
            val res = linux.exec(cmd, timeoutMs = 180_000L)
            runCatching { Log.i("UltimatoolSync", "restoreAgyBinary ok=${res.isSuccess} size=$expectedSize err=${res.stderr.take(200)}") }
            if (res.isSuccess) {
                lastSavedAgySize = expectedSize
                restoredAny = true
            }
        }

        // 1b. Restore cached Node.js v22 arm64 runtime if present
        if (restoreNodeRuntimeLocked(baseUrl)) {
            restoredAny = true
        }

        // 2. Restore remaining CLIs + harness-multitool state
        val rawTar = File(persistDir, "home-bins.tar")
        val gzTar = File(persistDir, "home-bins.tar.gz")
        val (name, tarFlag) = when {
            rawTar.isFile && rawTar.length() > 0L -> "home-bins.tar" to "-xf"
            gzTar.isFile && gzTar.length() > 0L -> "home-bins.tar.gz" to "-xzf"
            else -> return@withLock restoredAny
        }
        val url = "$baseUrl/persist/$name"
        val cmd = "mkdir -p \"\$HOME/.local/bin\" \"\$HOME/.local/lib\" && curl -fsS ${LinuxToolExecutor.shellQuote(url)} | tar $tarFlag - -C \"\$HOME\" 2>/dev/null || true"
        val res = linux.exec(cmd, timeoutMs = 120_000L)
        runCatching { Log.i("UltimatoolSync", "restoreHomeBinaries name=$name ok=${res.isSuccess} code=${res.exitCode} err=${res.stderr.take(200)}") }
        restoredAny || res.isSuccess
    }

    /**
     * Downloads Node.js v22.14.0 linux-arm64 ONCE natively on the Android host into
     * `files/persist/node-arm64.tar.gz` and extracts it into `~/.local/share/node-v22`
     * with symlinks in `~/.local/bin/{node,npm,npx}`. Completely eliminates slow 3-5 min
     * `apt-get install nodejs npm` inside Wasm AND persists `node` across app restarts.
     */
    suspend fun ensureNodeRuntimeInstalled(): Boolean = homeBinsMutex.withLock {
        val baseUrl = persistBaseUrlProvider() ?: return@withLock false
        val cached = File(persistDir, NODE_TARBALL_NAME)
        if (!cached.isFile || cached.length() < 10_000_000L) {
            val downloaded = withContext(Dispatchers.IO) {
                runCatching {
                    persistDir.mkdirs()
                    val tmp = File(persistDir, "$NODE_TARBALL_NAME.tmp")
                    val conn = (URL(NODE_DOWNLOAD_URL).openConnection() as HttpURLConnection).apply {
                        connectTimeout = 20_000
                        readTimeout = 120_000
                        instanceFollowRedirects = true
                    }
                    try {
                        if (conn.responseCode !in 200..299) {
                            throw IllegalStateException("HTTP ${conn.responseCode}")
                        }
                        conn.inputStream.use { input ->
                            tmp.outputStream().use { output ->
                                val buf = ByteArray(64 * 1024)
                                while (true) {
                                    val n = input.read(buf)
                                    if (n <= 0) break
                                    output.write(buf, 0, n)
                                }
                            }
                        }
                    } finally {
                        conn.disconnect()
                    }
                    if (tmp.length() < 10_000_000L) {
                        tmp.delete()
                        false
                    } else {
                        if (cached.exists()) cached.delete()
                        tmp.renameTo(cached)
                    }
                }.getOrElse { err ->
                    runCatching { Log.w("UltimatoolSync", "Node download failed: ${err.message}") }
                    false
                }
            }
            if (!downloaded) return@withLock false
        }
        restoreNodeRuntimeLocked(baseUrl)
    }

    private suspend fun restoreNodeRuntimeLocked(baseUrl: String): Boolean {
        val cached = File(persistDir, NODE_TARBALL_NAME)
        if (!cached.isFile || cached.length() < 10_000_000L) return false
        val already = linux.exec(
            "test -x \"\$HOME/.local/share/node-v22/bin/node\" && test -x \"\$HOME/.local/bin/npm\"",
            timeoutMs = 5_000L
        ).isSuccess
        if (already) return true
        val url = "$baseUrl/persist/$NODE_TARBALL_NAME"
        val cmd =
            "mkdir -p \"\$HOME/.local/bin\" \"\$HOME/.local/share/node-v22\" && " +
                "curl -fsS ${LinuxToolExecutor.shellQuote(url)} | tar -xzf - --strip-components=1 -C \"\$HOME/.local/share/node-v22\" && " +
                "ln -sf \"\$HOME/.local/share/node-v22/bin/node\" \"\$HOME/.local/bin/node\" && " +
                "ln -sf \"\$HOME/.local/share/node-v22/bin/npm\" \"\$HOME/.local/bin/npm\" && " +
                "ln -sf \"\$HOME/.local/share/node-v22/bin/npx\" \"\$HOME/.local/bin/npx\""
        val res = linux.exec(cmd, timeoutMs = 120_000L)
        runCatching { Log.i("UltimatoolSync", "restoreNodeRuntime ok=${res.isSuccess} code=${res.exitCode} err=${res.stderr.take(200)}") }
        return res.isSuccess
    }

    companion object {
        private const val NODE_TARBALL_NAME = "node-arm64.tar.gz"
        private const val NODE_DOWNLOAD_URL = "https://nodejs.org/dist/v22.14.0/node-v22.14.0-linux-arm64.tar.gz"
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
