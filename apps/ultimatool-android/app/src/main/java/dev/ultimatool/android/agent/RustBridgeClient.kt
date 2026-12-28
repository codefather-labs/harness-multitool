package dev.ultimatool.android.agent

import dev.ultimatool.android.harness.FlowchartStep
import dev.ultimatool.android.harness.KnowledgeNode
import dev.ultimatool.android.harness.LocalJournalEntry
import dev.ultimatool.android.linux.LinuxCommandExecutor
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.Base64

data class RustBridgeStatus(
    val state: String = "idle", // idle | installing | starting | ready | offline
    val version: String? = null,
    val daemonConnected: Boolean = false,
    val detail: String = ""
) {
    val isReady: Boolean get() = state == "ready"
}

data class RustChatPollResult(
    val latestSeq: Long,
    val events: List<JSONObject>
)

data class RustAuthorizedAdapter(
    val id: String,
    val label: String,
    val signedIn: Boolean,
    val accountSummary: String?,
    val models: List<String>
)

data class RustHookItem(
    val name: String,
    val event: String,
    val scope: String,
    val enabled: Boolean,
    val protocol: String?,
    val text: String?
)

data class RustProtocolItem(
    val name: String,
    val summary: String? = null,
    val source: String? = null
)

data class RustRouterRule(
    val pattern: String,
    val provider: String,
    val model: String
)

data class RustProjectCallback(
    val name: String,
    val description: String? = null,
    val standing: String = "unapproved",
    val subscribed: String = "no"
)

data class RustMonitorItem(
    val id: String,
    val name: String,
    val description: String = "",
    val status: String = "running"
)

data class RustTeamMember(
    val name: String,
    val admin: Boolean = false
)

data class RustTunnelState(
    val open: Boolean = false,
    val url: String? = null
)

data class RustSettingsSnapshot(
    val configPath: String? = null,
    val provider: String = "",
    val model: String = "",
    val promptLoad: String = "medium",
    val ollamaUrl: String = "http://127.0.0.1:11434",
    val hooksOff: List<String> = emptyList(),
    val enabledToolsCount: Int = 0,
    val mcpServers: List<String> = emptyList(),
    val mcpOff: List<String> = emptyList(),
    val planFirst: String = "remind",
    val maxTokens: Long = 64000L,
    val maxTurns: Long = 0L,
    val maxCostUsd: Double = 0.0,
    val zeroTrustMode: String = "off",
    val zeroTrustOnDanger: String = "escalate",
    val reviewerProvider: String = "",
    val reviewerModel: String = "",
    val compactAtTokens: Long = 0L,
    val mapMaxNodes: Long = 200L,
    val searchMaxLinked: Long = 100L,
    val routerConnected: Boolean = false,
    val routerPid: Long? = null,
    val routerPort: Long? = null,
    val routerSocketClients: Long? = null,
    val routerMemoryOps: Long? = null,
    val routerRssMb: Long? = null,
    val projectCallbacks: List<String> = emptyList(),
    val telegramOn: Boolean = false,
    val telegramRole: String = "—",
    val telegramNode: String = "—",
    val telegramPeers: Long? = null,
    val telegramBound: Long? = null,
    val telegramDelivered: Long? = null,
    val telegramHubPort: Long? = null,
    val telegramAllowedUsers: List<Long> = emptyList(),
    val voiceProvider: String = "whisper",
    val voiceModel: String = "base",
    val voiceDevice: String = "",
    val profiles: List<String> = listOf("default"),
    val activeProfile: String = "default",
    val onExit: String = "ask",
    val onLoss: String = "finish-work",
    val journalBackend: String = "sqlite",
    val journalHasSqlite: Boolean = false,
    val journalTracker: String = "none",
    val journalTrackerPlace: String = "",
    val gamesEnabled: Boolean = false,
    val gamesTexasHoldem: Boolean = true,
    val chatsDaemonWindows: Long = 0L,
    val chatsDaemonBusy: Long = 0L,
    val pipelineRetentionDays: Long = 14L,
    val stepDebugWindows: Long = 0L,
    val verifierGateActive: Boolean = false,
    val verifierGatePhase: String = "idle",
    val verifierGateRound: Int = 0,
    val monitors: List<RustMonitorItem> = emptyList(),
    val teamRemote: String = "",
    val teamMembers: List<RustTeamMember> = emptyList()
)

data class RustGraphSummary(
    val knowledgeNodes: List<KnowledgeNode>,
    val flowchartSteps: List<FlowchartStep>
)

data class MapPreviewNode(
    val id: Long,
    val kind: String,
    val text: String,
    val state: String,
    val active: Boolean = false
)

data class MapPreviewData(
    val id: Long,
    val kind: String, // "flowchart" | "mindmap"
    val title: String,
    val rootId: Long?,
    val state: String,
    val nodes: List<MapPreviewNode>
)

/**
 * Stateful reducer that applies normalized `desktop-bridge` events (`chat_poll_events`)
 * into Android's `UiChatMessage` list with full parity to Desktop Ultimatool's `App.tsx`.
 */
class RustChatEventProcessor(
    private val tabId: Long,
    initialMessages: List<UiChatMessage> = emptyList()
) {
    private val items = initialMessages.toMutableList()
    private val streamText = StringBuilder()
    private val streamThinking = StringBuilder()
    private var streamingMsgId: String? = null

    var statusText: String = ""
        private set
    var pendingAsk: RustPendingAsk? = null
        private set
    var finished: Boolean = false
        private set
    var activeMapId: Long? = null
        private set

    fun messages(): List<UiChatMessage> = items.toList()
    fun liveThinking(): String = streamThinking.toString()

    fun apply(ev: JSONObject): Boolean {
        val evTab = ev.optLong("tab", 0L)
        if (evTab != 0L && evTab != tabId) return false

        val kind = ev.optString("kind", ev.optString("type", "")).trim()
        if (kind.isEmpty()) return false

        when (kind) {
            "turn_started" -> {
                val prov = ev.optString("provider", "").trim()
                val model = ev.optString("model", "").trim()
                statusText = listOf(prov, model).filter { it.isNotEmpty() }.joinToString(" · ")
                    .ifBlank { "Running…" }
            }
            "text", "text_delta", "assistant_delta", "assistant" -> {
                val chunk = ev.optString("text", ev.optString("content", ""))
                if (chunk.isNotEmpty()) {
                    streamText.append(chunk)
                    statusText = "Typing…"
                    upsertStreamingAssistant()
                }
            }
            "thinking", "thinking_delta" -> {
                val chunk = ev.optString("text", ev.optString("content", ""))
                if (chunk.isNotEmpty()) {
                    streamThinking.append(chunk)
                    statusText = "Thinking…"
                    upsertStreamingAssistant()
                }
            }
            "tool_call", "tool_start", "tool" -> {
                flushStreamingAssistant()
                val callId = ev.optString("id", "").ifBlank { "tc-${System.nanoTime()}" }
                val name = ev.optString("name", ev.optString("tool_name", ev.optString("label", "tool")))
                val summary = ev.optString("summary", "")
                val input = ev.optString("input", "").ifBlank { null }
                val mapTab = ev.optString("map_tab", "").ifBlank { null }
                val mapId = if (ev.has("map_id") && !ev.isNull("map_id")) ev.optLong("map_id", 0L).takeIf { it > 0L } else null
                if (mapId != null && mapTab == "flowcharts") {
                    activeMapId = mapId
                }
                statusText = "Running $name…"
                val existingIdx = items.indexOfLast { it.role == "tool" && it.toolCallId == callId }
                if (existingIdx >= 0) {
                    val prev = items[existingIdx]
                    items[existingIdx] = prev.copy(
                        toolName = name,
                        content = summary.ifBlank { prev.content },
                        toolInput = input ?: prev.toolInput,
                        mapTab = mapTab ?: prev.mapTab,
                        mapId = mapId ?: prev.mapId
                    )
                } else {
                    items.add(
                        UiChatMessage(
                            id = "t-$callId",
                            role = "tool",
                            content = summary,
                            toolName = name,
                            toolCallId = callId,
                            toolInput = input,
                            toolStatus = "running",
                            meta = name,
                            mapTab = mapTab,
                            mapId = mapId
                        )
                    )
                }
            }
            "tool_decision" -> {
                val callId = ev.optString("id", "")
                val allowed = ev.optBoolean("allowed", true)
                val by = ev.optString("by", "").ifBlank { null }
                val reason = ev.optString("reason", "").ifBlank { null }
                val idx = items.indexOfLast { it.role == "tool" && (callId.isNotEmpty() && it.toolCallId == callId) }
                    .takeIf { it >= 0 } ?: items.indexOfLast { it.role == "tool" && it.toolStatus == "running" }
                if (idx >= 0) {
                    val prev = items[idx]
                    items[idx] = prev.copy(
                        decidedBy = by ?: prev.decidedBy,
                        toolStatus = if (!allowed) "denied" else prev.toolStatus,
                        toolOutput = if (!allowed && reason != null) reason else prev.toolOutput,
                        isError = !allowed || prev.isError
                    )
                }
            }
            "tool_result" -> {
                val callId = ev.optString("id", "")
                val isErr = ev.optBoolean("is_error", false)
                val output = ev.optString("output", "").ifBlank { null }
                val idx = items.indexOfLast { it.role == "tool" && (callId.isNotEmpty() && it.toolCallId == callId) }
                    .takeIf { it >= 0 } ?: items.indexOfLast { it.role == "tool" && it.toolStatus == "running" }
                if (idx >= 0) {
                    val prev = items[idx]
                    items[idx] = prev.copy(
                        toolStatus = if (prev.toolStatus == "denied") "denied" else if (isErr) "error" else "done",
                        toolOutput = output ?: prev.toolOutput,
                        isError = isErr || prev.isError
                    )
                } else {
                    items.add(
                        UiChatMessage(
                            role = "tool",
                            content = "",
                            toolName = "tool",
                            toolCallId = callId.ifBlank { null },
                            toolStatus = if (isErr) "error" else "done",
                            toolOutput = output,
                            isError = isErr
                        )
                    )
                }
            }
            "hook" -> {
                flushStreamingAssistant()
                val hookName = ev.optString("hook", ev.optString("label", "hook"))
                val point = ev.optString("point", "").ifBlank { null }
                val outcome = ev.optString("outcome", "reminder")
                val body = ev.optString("text", "")
                items.add(
                    UiChatMessage(
                        role = "hook",
                        content = body,
                        meta = hookName,
                        hookPoint = point,
                        hookOutcome = outcome,
                        isError = outcome == "blocked" || outcome == "failed"
                    )
                )
            }
            "inbound" -> {
                flushStreamingAssistant()
                val inKind = ev.optString("inbound_kind", "callback")
                val label = ev.optString("label", inKind)
                val body = ev.optString("text", "")
                if (body.isNotBlank()) {
                    items.add(
                        UiChatMessage(
                            role = "callback",
                            content = body,
                            inboundKind = inKind,
                            meta = label,
                            isError = inKind == "error"
                        )
                    )
                }
            }
            "turn_prompt" -> {
                val turn = ev.optLong("turn", 0L)
                val prov = ev.optString("provider", "")
                val model = ev.optString("model", "")
                val sysTok = ev.optLong("system_tokens", 0L)
                val toolsCount = ev.optLong("tools_count", 0L)
                val msgsCount = ev.optLong("messages_count", 0L)
                items.add(
                    UiChatMessage(
                        role = "turn_prompt",
                        content = "Turn #$turn · $sysTok sys tok · $toolsCount tools · $msgsCount msgs",
                        meta = listOf(prov, model).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "RAW" },
                        rawPromptJson = ev.toString(2)
                    )
                )
            }
            "ask", "permission" -> {
                val toolName = ev.optString("tool", ev.optString("label", ev.optString("name", "tool")))
                val summary = ev.optString("summary", ev.optString("detail", ev.optString("text", "")))
                pendingAsk = RustPendingAsk(tabId = tabId, toolName = toolName, summary = summary)
                statusText = "Waiting for approval…"
            }
            "ask_withdrawn" -> {
                pendingAsk = null
            }
            "task_state" -> {
                val to = ev.optString("to", "").lowercase()
                if (to == "running" || to == "verifying") {
                    if (statusText.isBlank()) statusText = if (to == "verifying") "Verifying…" else "Running…"
                }
            }
            "error" -> {
                flushStreamingAssistant()
                val msg = ev.optString("message", ev.optString("text", ev.optString("error", "Unknown error")))
                items.add(
                    UiChatMessage(
                        role = "callback",
                        content = msg,
                        inboundKind = "error",
                        meta = "ERROR",
                        isError = true
                    )
                )
                pendingAsk = null
                finished = true
            }
            "turn_finished", "done", "idle" -> {
                val usageSummary = formatUsageSummary(ev.optJSONObject("usage"), ev.optLong("cost_micro_usd", 0L))
                flushStreamingAssistant(usageSummary)
                pendingAsk = null
                finished = true
            }
            else -> return false
        }
        return true
    }

    private fun upsertStreamingAssistant() {
        val text = streamText.toString()
        val thinking = streamThinking.toString()
        val id = streamingMsgId
        if (id != null) {
            val idx = items.indexOfLast { it.id == id }
            if (idx >= 0) {
                items[idx] = items[idx].copy(content = text, thinking = thinking)
                return
            }
        }
        val created = UiChatMessage(role = "assistant", content = text, thinking = thinking)
        streamingMsgId = created.id
        items.add(created)
    }

    private fun flushStreamingAssistant(usageSummary: String? = null) {
        val id = streamingMsgId
        if (id != null && !usageSummary.isNullOrBlank()) {
            val idx = items.indexOfLast { it.id == id }
            if (idx >= 0) {
                items[idx] = items[idx].copy(usageSummary = usageSummary)
            }
        }
        streamingMsgId = null
        streamText.clear()
        streamThinking.clear()
    }

    private fun formatUsageSummary(usage: JSONObject?, costMicroUsd: Long): String? {
        val parts = mutableListOf<String>()
        if (usage != null) {
            val inp = usage.optLong("input_tokens", 0L)
            val out = usage.optLong("output_tokens", 0L)
            if (inp > 0L || out > 0L) parts.add("${inp}in / ${out}out tok")
        }
        if (costMicroUsd > 0L) {
            val usd = costMicroUsd / 1_000_000.0
            parts.add(String.format(java.util.Locale.US, "$%.4f", usd))
        }
        return parts.takeIf { it.isNotEmpty() }?.joinToString(" · ")
    }
}

/**
 * Thin Kotlin RPC client talking to the exact same Rust backend (`multitool bridge serve`,
 * backed by `harness-desktop-bridge`, `harness-session`, `harness-backend-agy`, `harness-daemon`)
 * running inside embedded Debian 13 (CON-255).
 */
class RustBridgeClient(
    private val linux: LinuxCommandExecutor,
    private val bridgeUrl: String = DEFAULT_BRIDGE_URL,
    private val defaultProject: String = DEFAULT_PROJECT,
    private val persistDir: File? = null,
    private val persistBaseUrlProvider: () -> String? = { null }
) {
    suspend fun checkHealth(): RustBridgeStatus {
        val res = linux.exec(
            "curl -sS --max-time 2 ${LinuxToolExecutor.shellQuote("$bridgeUrl/health")}",
            timeoutMs = 5_000L
        )
        if (!res.isSuccess || res.stdout.isBlank()) {
            return RustBridgeStatus(state = "offline", detail = res.stderr.ifBlank { "bridge not running" })
        }
        return runCatching {
            val obj = JSONObject(res.stdout.trim())
            if (obj.optBoolean("ok", false)) {
                RustBridgeStatus(
                    state = "ready",
                    version = obj.optString("version", "").ifBlank { null },
                    daemonConnected = obj.optBoolean("daemon_connected", false),
                    detail = "Rust backend ready"
                )
            } else {
                RustBridgeStatus(state = "offline", detail = obj.optString("error", "unhealthy"))
            }
        }.getOrElse {
            RustBridgeStatus(state = "offline", detail = "invalid health response")
        }
    }

    private val ensureMutex = Mutex()

    suspend fun ensureBridgeRunning(onStatus: (RustBridgeStatus) -> Unit = {}): RustBridgeStatus =
        ensureMutex.withLock {
            ensureBridgeRunningLocked(onStatus)
        }

    private suspend fun ensureBridgeRunningLocked(onStatus: (RustBridgeStatus) -> Unit = {}): RustBridgeStatus {
        val existing = checkHealth()
        if (existing.isReady) {
            onStatus(existing)
            return existing
        }

        // Verify `multitool bridge` exists in $HOME/.local/bin/multitool
        val hasBridge = linux.exec(
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; multitool bridge --help >/dev/null 2>&1",
            timeoutMs = 8_000L
        ).isSuccess

        if (!hasBridge) {
            val cachedHost = persistDir?.let { File(it, "multitool-aarch64.tar.gz") }
            val hasHostCache = cachedHost != null && cachedHost.isFile && cachedHost.length() >= 1_000_000L
            onStatus(
                RustBridgeStatus(
                    state = if (hasHostCache) "starting" else "installing",
                    detail = if (hasHostCache) "Restoring Rust backend from cache…" else "Downloading Rust backend (aarch64)…"
                )
            )
            val installedFromHostCache = tryInstallViaAndroidHostCache(onStatus)
            if (!installedFromHostCache) {
                val installCmd = """
                    set -e
                    mkdir -p "${'$'}HOME/.local/bin" "${'$'}HOME/workspace"
                    ARCH_URL="${'$'}(curl -fsSL --retry 3 --retry-delay 2 https://api.github.com/repos/codefather-labs/harness-multitool/releases/latest | grep -o 'https://[^"]*aarch64-unknown-linux-gnu\.tar\.gz' | grep -v '\.sha256' | head -n 1)"
                    if [ -z "${'$'}ARCH_URL" ]; then exit 2; fi
                    TMP_DIR="${'$'}(mktemp -d)"
                    curl -fsSL --retry 3 --retry-delay 2 "${'$'}ARCH_URL" -o "${'$'}TMP_DIR/mt.tar.gz"
                    tar -xzf "${'$'}TMP_DIR/mt.tar.gz" -C "${'$'}TMP_DIR"
                    BIN="${'$'}(find "${'$'}TMP_DIR" -maxdepth 4 -type f -name multitool | head -n 1)"
                    if [ -z "${'$'}BIN" ]; then rm -rf "${'$'}TMP_DIR"; exit 3; fi
                    mv -f "${'$'}BIN" "${'$'}HOME/.local/bin/multitool"
                    chmod +x "${'$'}HOME/.local/bin/multitool"
                    rm -rf "${'$'}TMP_DIR"
                """.trimIndent()
                val instRes = linux.exec(installCmd, timeoutMs = 180_000L)
                if (!instRes.isSuccess) {
                    val err = RustBridgeStatus(
                        state = "offline",
                        detail = "Rust backend install failed (${instRes.stderr.take(80).ifBlank { "exit ${instRes.exitCode}" }})"
                    )
                    onStatus(err)
                    return err
                }
            }
        }

        onStatus(RustBridgeStatus(state = "starting", detail = "Starting Rust Ultimatool daemon…"))
        val startCmd =
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; mkdir -p \"\$HOME/workspace\"; " +
                "nohup \"\$HOME/.local/bin/multitool\" bridge serve --bind 127.0.0.1:40730 --project \"\$HOME/workspace\" " +
                ">/tmp/multitool-bridge.log 2>&1 </dev/null &"
        linux.exec(startCmd, timeoutMs = 8_000L)

        repeat(40) {
            delay(500)
            val st = checkHealth()
            if (st.isReady) {
                onStatus(st)
                return st
            }
        }

        val failedLog = linux.exec("tail -n 2 /tmp/multitool-bridge.log 2>/dev/null || true", timeoutMs = 4_000L).stdout.trim()
        val failed = RustBridgeStatus(
            state = "offline",
            detail = if (failedLog.isNotBlank()) "Rust failed: ${failedLog.take(70)}" else "Rust backend failed to start"
        )
        onStatus(failed)
        return failed
    }

    /**
     * Downloads `multitool-*-aarch64-unknown-linux-gnu.tar.gz` using native Android HTTP
     * (fast, zero Wasm TLS issues, cached permanently in `filesDir/persist/multitool-aarch64.tar.gz`),
     * then streams it into Debian 13 over loopback HTTP and extracts `multitool` into `~/.local/bin`.
     */
    private suspend fun tryInstallViaAndroidHostCache(onStatus: (RustBridgeStatus) -> Unit): Boolean {
        val dir = persistDir ?: return false
        val baseUrl = persistBaseUrlProvider()?.takeIf { it.isNotBlank() } ?: return false
        val cachedTar = File(dir, "multitool-aarch64.tar.gz")
        if (!cachedTar.isFile || cachedTar.length() < 1_000_000L) {
            val ok = runCatching {
                dir.mkdirs()
                val releaseJson = fetchText("https://api.github.com/repos/codefather-labs/harness-multitool/releases/latest")
                val assets = JSONObject(releaseJson).optJSONArray("assets") ?: JSONArray()
                var dlUrl = ""
                for (i in 0 until assets.length()) {
                    val a = assets.optJSONObject(i) ?: continue
                    val name = a.optString("name", "")
                    if (name.contains("aarch64-unknown-linux-gnu.tar.gz") && !name.endsWith(".sha256")) {
                        dlUrl = a.optString("browser_download_url", "")
                        break
                    }
                }
                if (dlUrl.isBlank()) return false
                val tmp = File(dir, "multitool-aarch64.tar.gz.tmp")
                downloadFile(dlUrl, tmp) { pct ->
                    onStatus(RustBridgeStatus(state = "installing", detail = "Rust backend $pct%…"))
                }
                if (tmp.length() < 1_000_000L) {
                    tmp.delete()
                    return false
                }
                if (cachedTar.exists()) cachedTar.delete()
                tmp.renameTo(cachedTar)
            }.getOrDefault(false)
            if (!ok) return false
        }
        onStatus(RustBridgeStatus(state = "starting", detail = "Restoring Rust backend from cache…"))
        val localUrl = "$baseUrl/persist/multitool-aarch64.tar.gz"
        val unpackCmd = """
            set -e
            mkdir -p "${'$'}HOME/.local/bin" "${'$'}HOME/workspace"
            TMP_DIR="${'$'}(mktemp -d)"
            curl -fsS ${LinuxToolExecutor.shellQuote(localUrl)} | tar -xzf - -C "${'$'}TMP_DIR"
            BIN="${'$'}(find "${'$'}TMP_DIR" -maxdepth 4 -type f -name multitool | head -n 1)"
            if [ -z "${'$'}BIN" ]; then rm -rf "${'$'}TMP_DIR"; exit 3; fi
            mv -f "${'$'}BIN" "${'$'}HOME/.local/bin/multitool"
            chmod +x "${'$'}HOME/.local/bin/multitool"
            rm -rf "${'$'}TMP_DIR"
            "${'$'}HOME/.local/bin/multitool" bridge --help >/dev/null
        """.trimIndent()
        return linux.exec(unpackCmd, timeoutMs = 60_000L).isSuccess
    }

    private fun fetchText(urlStr: String): String {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = true
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", "HarnessUltimatoolAndroid")
        }
        return try {
            require(conn.responseCode in 200..299) { "HTTP ${conn.responseCode}" }
            conn.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            conn.disconnect()
        }
    }

    private fun downloadFile(urlStr: String, target: File, onPercent: (Int) -> Unit) {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = true
            connectTimeout = 15_000
            readTimeout = 60_000
            setRequestProperty("User-Agent", "HarnessUltimatoolAndroid")
        }
        try {
            require(conn.responseCode in 200..299) { "HTTP ${conn.responseCode}" }
            val total = conn.contentLengthLong
            var read = 0L
            var lastPct = -1
            conn.inputStream.use { input ->
                target.outputStream().use { output ->
                    val buf = ByteArray(32 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        output.write(buf, 0, n)
                        read += n
                        if (total > 0L) {
                            val pct = ((read * 100L) / total).toInt().coerceIn(0, 100)
                            if (pct >= lastPct + 10) {
                                lastPct = pct
                                onPercent(pct)
                            }
                        }
                    }
                }
            }
        } finally {
            conn.disconnect()
        }
    }

    suspend fun call(
        op: String,
        args: JSONObject = JSONObject(),
        project: String = defaultProject,
        sessionId: String? = null,
        timeoutMs: Long = 30_000L
    ): Result<JSONObject> {
        val envelope = JSONObject()
            .put("op", op)
            .put("project", project)
            .put("args", args)
        if (!sessionId.isNullOrBlank()) {
            envelope.put("session_id", sessionId)
        }
        val b64 = Base64.getEncoder().encodeToString(envelope.toString().toByteArray(Charsets.UTF_8))
        val maxSec = ((timeoutMs / 1000L).coerceIn(5L, 120L)).toInt()
        val cmd = "printf %s ${LinuxToolExecutor.shellQuote(b64)} | base64 -d | " +
            "curl -sS --max-time $maxSec -X POST -H 'Content-Type: application/json' " +
            "--data-binary @- ${LinuxToolExecutor.shellQuote("$bridgeUrl/rpc")}"
        val res = linux.exec(cmd, timeoutMs = timeoutMs + 2_000L)
        if (!res.isSuccess || res.stdout.isBlank()) {
            return Result.failure(
                IllegalStateException(res.stderr.ifBlank { res.error ?: "bridge RPC $op failed (exit ${res.exitCode})" })
            )
        }
        return runCatching {
            val parsed = JSONObject(res.stdout.trim())
            if (!parsed.optBoolean("ok", false)) {
                throw IllegalStateException(parsed.optString("error", "bridge op $op failed"))
            }
            val dataObj = parsed.optJSONObject("data")
            if (dataObj != null) {
                dataObj
            } else {
                JSONObject().put("value", parsed.opt("data"))
            }
        }
    }

    suspend fun chatAttach(tabId: Long, sessionId: String): Result<JSONObject> =
        call("chat_attach", JSONObject().put("tab_id", tabId).put("session_id", sessionId))

    suspend fun chatSend(
        tabId: Long,
        text: String,
        sessionId: String? = null,
        adapter: String? = null,
        model: String? = null,
        mode: String? = null
    ): Result<JSONObject> {
        val args = JSONObject()
            .put("tab_id", tabId)
            .put("text", text)
        if (!sessionId.isNullOrBlank()) args.put("session_id", sessionId)
        if (!adapter.isNullOrBlank()) args.put("adapter", adapter)
        if (!model.isNullOrBlank()) args.put("model", model)
        if (!mode.isNullOrBlank()) args.put("mode", mode)
        return call("chat_send", args, timeoutMs = 45_000L)
    }

    suspend fun chatPollEvents(afterSeq: Long, waitMs: Long = 0L): Result<RustChatPollResult> {
        // Lightweight single-process curl (no printf | base64 pipeline) for low-latency token streaming inside Wasm
        val args = JSONObject().put("after_seq", afterSeq)
        if (waitMs > 0L) args.put("wait_ms", waitMs.coerceIn(0L, 500L))
        val envelope = JSONObject()
            .put("op", "chat_poll_events")
            .put("project", defaultProject)
            .put("args", args)
        val cmd = "curl -sS --max-time 4 -X POST -H 'Content-Type: application/json' " +
            "-d ${LinuxToolExecutor.shellQuote(envelope.toString())} " +
            LinuxToolExecutor.shellQuote("$bridgeUrl/rpc")
        val res = linux.exec(cmd, timeoutMs = 6_000L)
        if (!res.isSuccess || res.stdout.isBlank()) {
            return Result.failure(
                IllegalStateException(res.stderr.ifBlank { res.error ?: "bridge RPC chat_poll_events failed (exit ${res.exitCode})" })
            )
        }
        return runCatching {
            val parsed = JSONObject(res.stdout.trim())
            if (!parsed.optBoolean("ok", false)) {
                throw IllegalStateException(parsed.optString("error", "bridge op chat_poll_events failed"))
            }
            val data = parsed.optJSONObject("data") ?: JSONObject()
            val arr = data.optJSONArray("events") ?: JSONArray()
            var maxSeq = 0L
            val list = buildList {
                for (i in 0 until arr.length()) {
                    val item = arr.optJSONObject(i) ?: continue
                    val itemSeq = item.optLong("seq", 0L)
                    if (itemSeq > maxSeq) maxSeq = itemSeq
                    // `desktop-bridge` wraps every item as `{ "seq": N, "event": { "kind": ... } }`
                    val inner = item.optJSONObject("event") ?: item
                    add(inner)
                }
            }
            val serverSeq = when {
                data.has("last_seq") -> data.optLong("last_seq", afterSeq)
                data.has("latest_seq") -> data.optLong("latest_seq", afterSeq)
                else -> afterSeq
            }
            // If server reset (serverSeq < afterSeq and events arrived), adopt server's new cursor
            val latest = if (serverSeq < afterSeq && list.isNotEmpty()) {
                maxOf(maxSeq, serverSeq)
            } else {
                maxOf(afterSeq, maxSeq, serverSeq)
            }
            RustChatPollResult(latestSeq = latest, events = list)
        }
    }

    suspend fun chatStop(tabId: Long): Result<JSONObject> =
        call("chat_stop", JSONObject().put("tab_id", tabId))

    suspend fun chatAnswer(tabId: Long, answer: String): Result<JSONObject> =
        call("chat_answer", JSONObject().put("tab_id", tabId).put("answer", answer))

    suspend fun authorizedModels(): Result<List<RustAuthorizedAdapter>> =
        call("authorized_models", JSONObject(), timeoutMs = 20_000L).map { data ->
            val arr = data.optJSONArray("adapters") ?: data.optJSONArray("providers") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("adapter", o.optString("id", o.optString("provider", ""))).trim()
                    if (id.isEmpty()) continue
                    val label = o.optString("label", o.optString("name", id))
                    val signedIn = o.optBoolean("authorized", o.optBoolean("signed_in", true))
                    val account = o.optString("account", o.optString("detail", "")).ifBlank { null }
                    val modelsArr = o.optJSONArray("models") ?: JSONArray()
                    val models = buildList {
                        for (j in 0 until modelsArr.length()) {
                            val m = modelsArr.opt(j)
                            when (m) {
                                is String -> if (m.isNotBlank()) add(m)
                                is JSONObject -> {
                                    val mid = m.optString("id", m.optString("name", ""))
                                    if (mid.isNotBlank()) add(mid)
                                }
                            }
                        }
                    }
                    add(RustAuthorizedAdapter(id, label, signedIn, account, models))
                }
            }
        }

    suspend fun settingsSnapshot(): Result<JSONObject> =
        call("settings_snapshot", JSONObject())

    suspend fun saveSettingsDefaults(patch: JSONObject): Result<JSONObject> =
        call("save_settings_defaults", patch)

    suspend fun saveProviderApiKey(provider: String, key: String): Result<JSONObject> =
        call("save_provider_api_key", JSONObject().put("provider", provider).put("key", key))

    suspend fun projectSessions(): Result<List<LocalSessionSummary>> =
        call("project_sessions", JSONObject()).map { data ->
            val arr = data.optJSONArray("sessions") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").trim()
                    if (id.isEmpty()) continue
                    val title = o.optString("title", id).ifBlank { id }
                    val updated = o.optLong("updated_at_ms", System.currentTimeMillis())
                    val count = o.optInt("message_count", 0)
                    add(LocalSessionSummary(id = id, title = title, updatedAtMs = updated, messageCount = count))
                }
            }
        }

    suspend fun projectSessionMessages(sessionId: String, limit: Int = 200): Result<List<UiChatMessage>> =
        call("project_session_messages", JSONObject().put("session_id", sessionId).put("limit", limit)).map { data ->
            val arr = data.optJSONArray("messages") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").ifBlank { "m-$i" }
                    val role = o.optString("role", o.optString("kind", "assistant"))
                    val content = o.optString("content", o.optString("text", ""))
                    val thinking = o.optString("thinking", "")
                    val label = o.optString("label", o.optString("tool_name", "")).ifBlank { null }
                    val callId = o.optString("call_id", "").ifBlank { null }
                    val input = o.optString("input", "").ifBlank { null }
                    val output = o.optString("output", "").ifBlank { null }
                    val status = o.optString("status", "done").ifBlank { "done" }
                    val decidedBy = o.optString("decided_by", "").ifBlank { null }
                    val point = o.optString("point", "").ifBlank { null }
                    val outcome = o.optString("outcome", "").ifBlank { null }
                    val kind = o.optString("kind", "").ifBlank { null }
                    val mapTab = o.optString("map_tab", "").ifBlank { null }
                    val mapId = if (o.has("map_id") && !o.isNull("map_id")) o.optLong("map_id", 0L).takeIf { it > 0L } else null
                    val atMs = o.optLong("at_ms", System.currentTimeMillis()).takeIf { it > 0L } ?: System.currentTimeMillis()
                    val isError = o.optBoolean("is_error", false) ||
                        status == "error" || status == "denied" ||
                        outcome == "blocked" || outcome == "failed" ||
                        kind == "error"
                    if (content.isNotBlank() || thinking.isNotBlank() || label != null || input != null || output != null) {
                        add(
                            UiChatMessage(
                                id = id,
                                role = role,
                                content = content,
                                thinking = thinking,
                                toolName = if (role == "tool") (label ?: "tool") else null,
                                toolInput = input,
                                toolCallId = callId,
                                toolStatus = status,
                                toolOutput = output,
                                decidedBy = decidedBy,
                                hookPoint = point,
                                hookOutcome = outcome,
                                inboundKind = if (role == "callback") (kind ?: "callback") else null,
                                meta = label,
                                mapTab = mapTab,
                                mapId = mapId,
                                rawPromptJson = if (role == "turn_prompt") o.toString(2) else null,
                                isError = isError,
                                timestampMs = atMs
                            )
                        )
                    }
                }
            }
        }

    suspend fun projectMapPreview(mapId: Long): Result<MapPreviewData> =
        call("project_map_preview", JSONObject().put("map_id", mapId), timeoutMs = 10_000L).map { data ->
            val nodesArr = data.optJSONArray("nodes") ?: JSONArray()
            val nodes = buildList {
                for (i in 0 until nodesArr.length()) {
                    val n = nodesArr.optJSONObject(i) ?: continue
                    add(
                        MapPreviewNode(
                            id = n.optLong("id", i.toLong()),
                            kind = n.optString("kind", "note"),
                            text = n.optString("text", ""),
                            state = n.optString("state", "open"),
                            active = n.optBoolean("active", false)
                        )
                    )
                }
            }
            MapPreviewData(
                id = data.optLong("id", mapId),
                kind = data.optString("kind", "flowchart"),
                title = data.optString("title", "Map #$mapId"),
                rootId = if (data.has("root") && !data.isNull("root")) data.optLong("root") else null,
                state = data.optString("state", "open"),
                nodes = nodes
            )
        }

    suspend fun journalBrowse(
        query: String? = null,
        flag: String? = null,
        open: Boolean? = null,
        limit: Int = 50
    ): Result<List<LocalJournalEntry>> {
        val args = JSONObject().put("limit", limit)
        if (!query.isNullOrBlank()) args.put("query", query)
        if (!flag.isNullOrBlank()) args.put("flag", flag)
        if (open != null) args.put("open", open)
        return call("journal_browse", args).map { data ->
            val arr = data.optJSONArray("entries") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val flags = mutableListOf<String>()
                    val fArr = o.optJSONArray("flags")
                    if (fArr != null) {
                        for (j in 0 until fArr.length()) {
                            val item = fArr.opt(j)
                            when (item) {
                                is String -> if (item.isNotBlank()) flags.add(item)
                                is JSONObject -> item.optString("flag", "").takeIf { it.isNotBlank() }?.let { flags.add(it) }
                            }
                        }
                    }
                    add(
                        LocalJournalEntry(
                            id = o.optInt("id", i + 1),
                            scopeId = defaultProject,
                            category = o.optString("category", "note"),
                            body = o.optString("body", ""),
                            flags = flags,
                            open = o.optBoolean("open", false),
                            resolution = o.optString("resolution", "").ifBlank { null }
                        )
                    )
                }
            }
        }
    }

    suspend fun journalAddTodo(body: String, tags: List<String> = emptyList()): Result<JSONObject> =
        call("journal_add_todo", JSONObject().put("body", body).put("tags", JSONArray(tags)))

    suspend fun graphSnapshot(): Result<RustGraphSummary> =
        call("graph_snapshot", JSONObject()).map { data ->
            val mapsArr = data.optJSONArray("maps") ?: JSONArray()
            val knowledge = mutableListOf<KnowledgeNode>()
            val flowSteps = mutableListOf<FlowchartStep>()
            for (i in 0 until mapsArr.length()) {
                val m = mapsArr.optJSONObject(i) ?: continue
                val id = m.optInt("id", i + 1)
                val kind = m.optString("kind", "mindmap")
                val title = m.optString("title", "Map #$id")
                val state = m.optString("state", "open")
                if (kind.equals("flowchart", ignoreCase = true)) {
                    flowSteps.add(FlowchartStep(id = id, scopeId = defaultProject, title = title, status = state))
                } else {
                    knowledge.add(KnowledgeNode(id = id, scopeId = defaultProject, kind = kind, title = title, detail = "state: $state"))
                }
            }
            RustGraphSummary(knowledgeNodes = knowledge, flowchartSteps = flowSteps)
        }

    suspend fun hooksList(): Result<List<RustHookItem>> =
        call("hooks_list", JSONObject()).map { data ->
            val arr = data.optJSONArray("hooks") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    add(
                        RustHookItem(
                            name = o.optString("name", ""),
                            event = o.optString("event", "pre-message"),
                            scope = o.optString("scope", "project"),
                            enabled = o.optBoolean("enabled", true),
                            protocol = o.optString("protocol", "").ifBlank { null },
                            text = o.optString("text", "").ifBlank { null }
                        )
                    )
                }
            }
        }

    suspend fun hooksToggle(name: String, scope: String, enabled: Boolean): Result<JSONObject> =
        call("hooks_toggle", JSONObject().put("name", name).put("scope", scope).put("enabled", enabled))

    suspend fun hooksCreate(
        name: String,
        event: String,
        scope: String,
        text: String? = null,
        protocol: String? = null
    ): Result<JSONObject> {
        val args = JSONObject()
            .put("name", name)
            .put("event", event)
            .put("scope", scope)
        if (!text.isNullOrBlank()) args.put("text", text)
        if (!protocol.isNullOrBlank()) args.put("protocol", protocol)
        return call("hooks_create", args)
    }

    suspend fun hooksDelete(name: String, scope: String): Result<JSONObject> =
        call("hooks_delete", JSONObject().put("name", name).put("scope", scope))

    suspend fun syncMcpServers(): Result<JSONObject> =
        call("sync_mcp_servers", JSONObject(), timeoutMs = 20_000L)

    suspend fun routerRules(): Result<List<RustRouterRule>> =
        call("router_rules", JSONObject()).map { data ->
            val arr = data.optJSONArray("rules") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val pattern = o.optString("pattern", "").trim()
                    if (pattern.isEmpty()) continue
                    add(
                        RustRouterRule(
                            pattern = pattern,
                            provider = o.optString("provider", ""),
                            model = o.optString("model", "")
                        )
                    )
                }
            }
        }

    suspend fun saveRouterRules(rules: List<RustRouterRule>): Result<JSONObject> {
        val arr = JSONArray()
        rules.forEach { r ->
            arr.put(
                JSONObject()
                    .put("pattern", r.pattern)
                    .put("provider", r.provider)
                    .put("model", r.model)
            )
        }
        return call("save_router_rules", JSONObject().put("rules", arr))
    }

    suspend fun dashboardTunnelAction(action: String): Result<RustTunnelState> =
        call("dashboard_tunnel_action", JSONObject().put("action", action), timeoutMs = 20_000L).map { data ->
            RustTunnelState(
                open = data.optBoolean("open", false),
                url = data.optString("url", "").ifBlank { null }
            )
        }

    suspend fun projectCallbacksList(tabId: Long? = null): Result<List<RustProjectCallback>> {
        val args = JSONObject()
        if (tabId != null) args.put("tab_id", tabId)
        return call("project_callbacks_list", args).map { data ->
            val arr = data.optJSONArray("callbacks") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val name = o.optString("name", "").trim()
                    if (name.isEmpty()) continue
                    add(
                        RustProjectCallback(
                            name = name,
                            description = o.optString("description", "").ifBlank { null },
                            standing = o.optString("standing", "unapproved"),
                            subscribed = o.optString("subscribed", "no")
                        )
                    )
                }
            }
        }
    }

    suspend fun callbackApproveAndSubscribe(
        tabId: Long,
        name: String,
        on: Boolean,
        approve: Boolean
    ): Result<JSONObject> = call(
        "callback_approve_and_subscribe",
        JSONObject()
            .put("tab_id", tabId)
            .put("name", name)
            .put("on", on)
            .put("approve", approve)
    )

    suspend fun reloadCallbacks(): Result<JSONObject> =
        call("reload_callbacks", JSONObject())

    suspend fun saveCommsAdminSettings(patch: JSONObject): Result<JSONObject> =
        call("save_comms_admin_settings", patch)

    suspend fun telegramMeshStepDown(): Result<JSONObject> =
        call("telegram_mesh_step_down", JSONObject())

    suspend fun profileManage(action: String, name: String): Result<JSONObject> =
        call("profile_manage", JSONObject().put("action", action).put("name", name))

    suspend fun teamManage(
        action: String,
        name: String? = null,
        admin: Boolean = false,
        remote: String? = null
    ): Result<JSONObject> {
        val args = JSONObject().put("action", action).put("admin", admin)
        if (name != null) args.put("name", name)
        if (remote != null) args.put("remote", remote)
        return call("team_manage", args)
    }

    suspend fun journalMigrate(
        adapter: String,
        url: String,
        database: String,
        user: String,
        password: String
    ): Result<JSONObject> = call(
        "journal_migrate_bridge",
        JSONObject()
            .put("adapter", adapter)
            .put("url", url)
            .put("database", database)
            .put("user", user)
            .put("password", password),
        timeoutMs = 60_000L
    )

    suspend fun chatDeleteSession(sessionId: String): Result<JSONObject> =
        call("chat_delete_session", JSONObject().put("session_id", sessionId))

    suspend fun chatDumpZip(sessionId: String): Result<JSONObject> =
        call("chat_dump_zip", JSONObject().put("session_id", sessionId))

    suspend fun monitorStop(id: String): Result<JSONObject> =
        call("monitor_stop", JSONObject().put("id", id))

    suspend fun settingsSnapshotParsed(): Result<RustSettingsSnapshot> =
        settingsSnapshot().map { parseSettingsSnapshot(it) }

    suspend fun protocolsList(): Result<List<RustProtocolItem>> =
        call("protocols_list", JSONObject()).map { data ->
            val arr = data.optJSONArray("protocols") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val item = arr.opt(i)
                    when (item) {
                        is String -> if (item.isNotBlank()) add(RustProtocolItem(name = item))
                        is JSONObject -> {
                            val name = item.optString("name", "").trim()
                            if (name.isNotEmpty()) {
                                val summary = item.optString("summary", item.optString("description", "")).ifBlank { null }
                                val source = item.optString("source", item.optString("origin", "")).ifBlank { null }
                                add(RustProtocolItem(name = name, summary = summary, source = source))
                            }
                        }
                    }
                }
            }
        }

    companion object {
        const val DEFAULT_BRIDGE_URL = "http://127.0.0.1:40730"
        const val DEFAULT_PROJECT = "/home/user/workspace"

        fun parseSettingsSnapshot(data: JSONObject): RustSettingsSnapshot {
            fun strList(arr: JSONArray?): List<String> = buildList {
                if (arr == null) return@buildList
                for (i in 0 until arr.length()) {
                    arr.optString(i, "").takeIf { it.isNotBlank() }?.let { add(it) }
                }
            }
            fun longList(arr: JSONArray?): List<Long> = buildList {
                if (arr == null) return@buildList
                for (i in 0 until arr.length()) {
                    val v = arr.optLong(i, -1L)
                    if (v > 0L) add(v)
                }
            }
            fun optLongOrNull(o: JSONObject?, key: String): Long? =
                if (o != null && o.has(key) && !o.isNull(key)) o.optLong(key) else null

            val prov = data.optJSONObject("provider")
            val tools = data.optJSONObject("tools")
            val policy = data.optJSONObject("policy")
            val zt = policy?.optJSONObject("zero_trust")
            val mem = data.optJSONObject("memory")
            val router = data.optJSONObject("router")
            val cbs = data.optJSONObject("callbacks")
            val tg = data.optJSONObject("telegram")
            val tgLive = tg?.optJSONObject("live")
            val voice = data.optJSONObject("voice")
            val beh = data.optJSONObject("behaviour")
            val jrn = data.optJSONObject("journal")
            val games = data.optJSONObject("games")
            val chats = data.optJSONObject("chats")
            val pipe = data.optJSONObject("pipelines")
            val vg = pipe?.optJSONObject("verifier_gate")
            val team = data.optJSONObject("team")

            val monitors = buildList {
                val arr = pipe?.optJSONArray("monitors")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val m = arr.optJSONObject(i) ?: continue
                        val id = m.optString("id", "").trim()
                        if (id.isEmpty()) continue
                        add(
                            RustMonitorItem(
                                id = id,
                                name = m.optString("name", id).ifBlank { id },
                                description = m.optString("description", ""),
                                status = m.optString("status", "running")
                            )
                        )
                    }
                }
            }
            val teamMembers = buildList {
                val arr = team?.optJSONArray("members")
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val m = arr.optJSONObject(i) ?: continue
                        val name = m.optString("name", "").trim()
                        if (name.isEmpty()) continue
                        add(RustTeamMember(name = name, admin = m.optBoolean("admin", false)))
                    }
                }
            }

            return RustSettingsSnapshot(
                configPath = data.optString("config_path", "").ifBlank { null },
                provider = prov?.optString("provider", "").orEmpty(),
                model = prov?.optString("model", "").orEmpty(),
                promptLoad = prov?.optString("prompt_load", "medium").orEmpty().ifBlank { "medium" },
                ollamaUrl = prov?.optString("ollama_url", "http://127.0.0.1:11434").orEmpty(),
                hooksOff = strList(prov?.optJSONArray("hooks_off")),
                enabledToolsCount = tools?.optJSONArray("enabled")?.length() ?: 0,
                mcpServers = strList(tools?.optJSONArray("mcp_servers")),
                mcpOff = strList(tools?.optJSONArray("mcp_off")),
                planFirst = policy?.optString("plan_first", "remind").orEmpty().ifBlank { "remind" },
                maxTokens = policy?.optLong("max_tokens", 64000L) ?: 64000L,
                maxTurns = policy?.optLong("max_turns", 0L) ?: 0L,
                maxCostUsd = policy?.optDouble("max_cost_usd", 0.0)?.takeIf { !it.isNaN() } ?: 0.0,
                zeroTrustMode = zt?.optString("mode", "off").orEmpty().ifBlank { "off" },
                zeroTrustOnDanger = zt?.optString("on_danger", "escalate").orEmpty().ifBlank { "escalate" },
                reviewerProvider = zt?.optString("reviewer_provider", "").orEmpty(),
                reviewerModel = zt?.optString("reviewer_model", "").orEmpty(),
                compactAtTokens = mem?.optLong("compact_at_tokens", 0L) ?: 0L,
                mapMaxNodes = mem?.optLong("map_max_nodes", 200L) ?: 200L,
                searchMaxLinked = mem?.optLong("search_max_linked", 100L) ?: 100L,
                routerConnected = router?.optBoolean("connected", false) ?: false,
                routerPid = optLongOrNull(router, "pid"),
                routerPort = optLongOrNull(router, "port"),
                routerSocketClients = optLongOrNull(router, "socket_clients"),
                routerMemoryOps = optLongOrNull(router, "memory_ops"),
                routerRssMb = optLongOrNull(router, "rss_mb"),
                projectCallbacks = strList(cbs?.optJSONArray("project_callbacks")),
                telegramOn = tgLive?.optBoolean("on", false) ?: false,
                telegramRole = tgLive?.optString("role", tg?.optString("role", "—") ?: "—").orEmpty().ifBlank { "—" },
                telegramNode = tgLive?.optString("node", tg?.optString("node", "—") ?: "—").orEmpty().ifBlank { "—" },
                telegramPeers = optLongOrNull(tgLive, "peers"),
                telegramBound = optLongOrNull(tgLive, "bound"),
                telegramDelivered = optLongOrNull(tgLive, "delivered"),
                telegramHubPort = optLongOrNull(tgLive, "hub_port"),
                telegramAllowedUsers = longList(tg?.optJSONArray("allowed_users")),
                voiceProvider = voice?.optString("provider", "whisper").orEmpty().ifBlank { "whisper" },
                voiceModel = voice?.optString("model", "base").orEmpty().ifBlank { "base" },
                voiceDevice = voice?.optString("device", "").orEmpty(),
                profiles = strList(data.optJSONArray("profiles")).ifEmpty { listOf("default") },
                activeProfile = data.optString("active_profile", "default").ifBlank { "default" },
                onExit = beh?.optString("on_exit", "ask").orEmpty().ifBlank { "ask" },
                onLoss = beh?.optString("on_loss", "finish-work").orEmpty().ifBlank { "finish-work" },
                journalBackend = jrn?.optString("backend", "sqlite").orEmpty().ifBlank { "sqlite" },
                journalHasSqlite = jrn?.optBoolean("has_sqlite", false) ?: false,
                journalTracker = jrn?.optString("tracker", "none").orEmpty().ifBlank { "none" },
                journalTrackerPlace = jrn?.optString("tracker_place", "").orEmpty(),
                gamesEnabled = games?.optBoolean("enabled", false) ?: false,
                gamesTexasHoldem = games?.optBoolean("texas_holdem", true) ?: true,
                chatsDaemonWindows = chats?.optLong("daemon_windows", 0L) ?: 0L,
                chatsDaemonBusy = chats?.optLong("daemon_busy", 0L) ?: 0L,
                pipelineRetentionDays = pipe?.optLong("retention_days", 14L) ?: 14L,
                stepDebugWindows = pipe?.optLong("step_debug_windows", 0L) ?: 0L,
                verifierGateActive = vg?.optBoolean("active", false) ?: false,
                verifierGatePhase = vg?.optString("phase", "idle").orEmpty().ifBlank { "idle" },
                verifierGateRound = vg?.optInt("round", 0) ?: 0,
                monitors = monitors,
                teamRemote = team?.optString("remote", "").orEmpty(),
                teamMembers = teamMembers
            )
        }
    }
}
