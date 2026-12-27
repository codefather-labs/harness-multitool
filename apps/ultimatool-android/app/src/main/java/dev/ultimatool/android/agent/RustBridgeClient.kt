package dev.ultimatool.android.agent

import dev.ultimatool.android.harness.FlowchartStep
import dev.ultimatool.android.harness.KnowledgeNode
import dev.ultimatool.android.harness.LocalJournalEntry
import dev.ultimatool.android.linux.LinuxCommandExecutor
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject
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

data class RustGraphSummary(
    val knowledgeNodes: List<KnowledgeNode>,
    val flowchartSteps: List<FlowchartStep>
)

/**
 * Thin Kotlin RPC client talking to the exact same Rust backend (`multitool bridge serve`,
 * backed by `harness-desktop-bridge`, `harness-session`, `harness-backend-agy`, `harness-daemon`)
 * running inside embedded Debian 13 (CON-255).
 */
class RustBridgeClient(
    private val linux: LinuxCommandExecutor,
    private val bridgeUrl: String = DEFAULT_BRIDGE_URL,
    private val defaultProject: String = DEFAULT_PROJECT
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

    suspend fun ensureBridgeRunning(onStatus: (RustBridgeStatus) -> Unit = {}): RustBridgeStatus {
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
            onStatus(RustBridgeStatus(state = "installing", detail = "Downloading Rust backend (aarch64)…"))
            val installCmd = """
                set -e
                mkdir -p "${'$'}HOME/.local/bin" /workspace
                ARCH_URL="${'$'}(curl -fsSL https://api.github.com/repos/codefather-labs/harness-multitool/releases/latest | python3 -c 'import sys,json; assets=json.load(sys.stdin).get("assets",[]); print(next((a["browser_download_url"] for a in assets if "aarch64-unknown-linux-gnu.tar.gz" in a.get("name","") and not a.get("name","").endswith(".sha256")), ""))')"
                if [ -z "${'$'}ARCH_URL" ]; then exit 2; fi
                TMP_DIR="${'$'}(mktemp -d)"
                curl -fsSL "${'$'}ARCH_URL" -o "${'$'}TMP_DIR/mt.tar.gz"
                tar -xzf "${'$'}TMP_DIR/mt.tar.gz" -C "${'$'}TMP_DIR"
                BIN="${'$'}(find "${'$'}TMP_DIR" -maxdepth 3 -type f -name multitool | head -n 1)"
                if [ -z "${'$'}BIN" ]; then rm -rf "${'$'}TMP_DIR"; exit 3; fi
                install -m 0755 "${'$'}BIN" "${'$'}HOME/.local/bin/multitool"
                rm -rf "${'$'}TMP_DIR"
            """.trimIndent()
            val instRes = linux.exec(installCmd, timeoutMs = 120_000L)
            if (!instRes.isSuccess) {
                val err = RustBridgeStatus(
                    state = "offline",
                    detail = "Rust backend install failed (${instRes.stderr.take(80).ifBlank { "exit ${instRes.exitCode}" }})"
                )
                onStatus(err)
                return err
            }
        }

        onStatus(RustBridgeStatus(state = "starting", detail = "Starting Rust Ultimatool daemon…"))
        val startCmd =
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; mkdir -p ${LinuxToolExecutor.shellQuote(defaultProject)}; " +
                "nohup multitool bridge serve --bind 127.0.0.1:40730 --project ${LinuxToolExecutor.shellQuote(defaultProject)} " +
                ">/tmp/multitool-bridge.log 2>&1 </dev/null &"
        linux.exec(startCmd, timeoutMs = 8_000L)

        repeat(12) {
            delay(500)
            val st = checkHealth()
            if (st.isReady) {
                onStatus(st)
                return st
            }
        }

        val failed = RustBridgeStatus(state = "offline", detail = "Rust backend failed to start")
        onStatus(failed)
        return failed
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

    suspend fun chatPollEvents(afterSeq: Long): Result<RustChatPollResult> =
        call("chat_poll_events", JSONObject().put("after_seq", afterSeq), timeoutMs = 10_000L).map { data ->
            val arr = data.optJSONArray("events") ?: JSONArray()
            val list = buildList {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { add(it) }
                }
            }
            val latest = data.optLong("latest_seq", afterSeq).coerceAtLeast(afterSeq)
            RustChatPollResult(latestSeq = latest, events = list)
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
                    val id = o.optString("id", o.optString("provider", "")).trim()
                    if (id.isEmpty()) continue
                    val label = o.optString("label", o.optString("name", id))
                    val signedIn = o.optBoolean("authorized", o.optBoolean("signed_in", false))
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
                    val role = o.optString("role", o.optString("kind", "assistant"))
                    val content = o.optString("text", o.optString("content", ""))
                    val thinking = o.optString("thinking", "")
                    val toolName = o.optString("tool_name", o.optString("label", "")).ifBlank { null }
                    val isError = o.optBoolean("is_error", false)
                    if (content.isNotBlank() || thinking.isNotBlank() || toolName != null) {
                        add(
                            UiChatMessage(
                                role = role,
                                content = content,
                                thinking = thinking,
                                toolName = toolName,
                                isError = isError
                            )
                        )
                    }
                }
            }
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

    suspend fun protocolsList(): Result<List<String>> =
        call("protocols_list", JSONObject()).map { data ->
            val arr = data.optJSONArray("protocols") ?: JSONArray()
            buildList {
                for (i in 0 until arr.length()) {
                    val item = arr.opt(i)
                    when (item) {
                        is String -> if (item.isNotBlank()) add(item)
                        is JSONObject -> item.optString("name", "").takeIf { it.isNotBlank() }?.let { add(it) }
                    }
                }
            }
        }

    companion object {
        const val DEFAULT_BRIDGE_URL = "http://127.0.0.1:40730"
        const val DEFAULT_PROJECT = "/workspace"
    }
}
