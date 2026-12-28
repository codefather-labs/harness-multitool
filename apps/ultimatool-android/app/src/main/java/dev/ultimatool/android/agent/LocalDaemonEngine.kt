package dev.ultimatool.android.agent

import dev.ultimatool.android.harness.HarnessPipelineMode
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

enum class ToolApprovalPolicy {
    ASK_EVERY_CALL,
    ALLOW_ALL
}

data class UiChatMessage(
    val id: String = UUID.randomUUID().toString(),
    val role: String, // "user" | "assistant" | "tool" | "hook" | "callback" | "turn_prompt" | "system"
    val content: String,
    val thinking: String = "",
    val toolName: String? = null,
    val toolInput: String? = null,
    val toolCallId: String? = null,
    val toolStatus: String = "done", // "running" | "done" | "error" | "denied"
    val toolOutput: String? = null,
    val decidedBy: String? = null,
    val hookPoint: String? = null,
    val hookOutcome: String? = null,
    val inboundKind: String? = null,
    val meta: String? = null,
    val mapTab: String? = null, // "flowcharts" | "mindmaps"
    val mapId: Long? = null,
    val rawPromptJson: String? = null,
    val usageSummary: String? = null,
    val isError: Boolean = false,
    val timestampMs: Long = System.currentTimeMillis()
)

data class RustPendingAsk(
    val tabId: Long,
    val toolName: String,
    val summary: String,
    val isPlanOrProtocol: Boolean = toolName.contains("plan_exit", ignoreCase = true) ||
        toolName.contains("protocol", ignoreCase = true)
)

data class PendingToolApproval(
    val call: ToolCallRequest,
    val deferred: CompletableDeferred<Boolean>
)

data class LocalSessionSummary(
    val id: String,
    val title: String,
    val updatedAtMs: Long,
    val messageCount: Int
)

data class LocalDaemonState(
    val sessionId: String = "default",
    val running: Boolean = false,
    val statusText: String = "Idle",
    val messages: List<UiChatMessage> = emptyList(),
    val pendingApproval: PendingToolApproval? = null
)

class LocalDaemonEngine(
    private val llmClient: LlmClient,
    private val toolExecutor: LinuxToolExecutor,
    private val storageDir: File? = null,
    private val maxToolSteps: Int = 12
) {
    private val _state = MutableStateFlow(LocalDaemonState())
    val state: StateFlow<LocalDaemonState> = _state.asStateFlow()

    private val history = mutableListOf<LlmMessage>()

    companion object {
        const val DEFAULT_SYSTEM_PROMPT =
            "You are Harness Ultimatool running on Android with a real embedded Linux 7.3+ kernel (aarch64). " +
                "You have full access to shell, read_file, write_file, edit_file, list_dir, and search_files " +
                "executing directly inside the embedded Linux system (/workspace). " +
                "Be concise, factual, and verify results with tools when asked to inspect or build anything."
    }

    fun newSession(): String {
        val id = "sess-${System.currentTimeMillis()}"
        history.clear()
        _state.value = LocalDaemonState(sessionId = id)
        persistCurrentSession()
        return id
    }

    fun loadSession(sessionId: String) {
        val file = sessionFile(sessionId) ?: return
        if (!file.isFile) return
        runCatching {
            val obj = JSONObject(file.readText(Charsets.UTF_8))
            val arr = obj.optJSONArray("messages") ?: JSONArray()
            val uiMsgs = mutableListOf<UiChatMessage>()
            history.clear()
            for (i in 0 until arr.length()) {
                val m = arr.optJSONObject(i) ?: continue
                val role = m.optString("role", "user")
                val content = m.optString("content", "")
                uiMsgs.add(
                    UiChatMessage(
                        id = m.optString("id", UUID.randomUUID().toString()),
                        role = role,
                        content = content,
                        thinking = m.optString("thinking", ""),
                        toolName = m.optString("toolName", "").ifBlank { null },
                        toolInput = m.optString("toolInput", "").ifBlank { null },
                        isError = m.optBoolean("isError", false),
                        timestampMs = m.optLong("timestampMs", System.currentTimeMillis())
                    )
                )
                if (role == "user" || role == "assistant") {
                    history.add(LlmMessage(role = role, content = content))
                }
            }
            _state.value = LocalDaemonState(sessionId = sessionId, messages = uiMsgs)
        }
    }

    fun listSessions(): List<LocalSessionSummary> {
        val dir = storageDir ?: return emptyList()
        if (!dir.isDirectory) return emptyList()
        return dir.listFiles { f -> f.extension == "json" }
            .orEmpty()
            .mapNotNull { file ->
                runCatching {
                    val obj = JSONObject(file.readText(Charsets.UTF_8))
                    val arr = obj.optJSONArray("messages") ?: JSONArray()
                    val firstUser = (0 until arr.length())
                        .mapNotNull { arr.optJSONObject(it) }
                        .firstOrNull { it.optString("role") == "user" }
                        ?.optString("content")
                        ?.take(48)
                        ?: "New Linux Chat"
                    LocalSessionSummary(
                        id = file.nameWithoutExtension,
                        title = firstUser,
                        updatedAtMs = file.lastModified(),
                        messageCount = arr.length()
                    )
                }.getOrNull()
            }
            .sortedByDescending { it.updatedAtMs }
    }

    fun resolveApproval(approved: Boolean) {
        val pending = _state.value.pendingApproval ?: return
        _state.value = _state.value.copy(pendingApproval = null)
        pending.deferred.complete(approved)
    }

    suspend fun sendUserMessage(
        text: String,
        config: ProviderConfig,
        approvalPolicy: ToolApprovalPolicy = ToolApprovalPolicy.ASK_EVERY_CALL,
        pipelineMode: HarnessPipelineMode = HarnessPipelineMode.NORMAL,
        enabledTools: Set<String> = LinuxToolExecutor.defaultToolSpecs().map { it.name }.toSet()
    ) {
        val trimmed = text.trim()
        if (trimmed.isEmpty() || _state.value.running) return

        appendUiMessage(UiChatMessage(role = "user", content = trimmed))
        history.add(LlmMessage(role = "user", content = trimmed))
        _state.value = _state.value.copy(running = true, statusText = "Thinking…")
        persistCurrentSession()

        val tools = LinuxToolExecutor.defaultToolSpecs().filter { spec ->
            spec.name in enabledTools && (!pipelineMode.readOnlyToolsOnly || spec.name in setOf("read_file", "list_dir", "search_files"))
        }
        val effectiveSystemPrompt = buildString {
            append(DEFAULT_SYSTEM_PROMPT)
            if (pipelineMode != HarnessPipelineMode.NORMAL) {
                append("\nActive Harness Mode: ").append(pipelineMode.label).append(".")
                if (pipelineMode.readOnlyToolsOnly) {
                    append(" Planning Pipeline is active: read-only analysis only; do not modify workspace files.")
                }
            }
        }
        try {
            var step = 0
            while (step < maxToolSteps) {
                step++
                val response = llmClient.complete(config, effectiveSystemPrompt, history.toList(), tools)
                if (response.content.isNotBlank() || response.thinking.isNotBlank()) {
                    appendUiMessage(
                        UiChatMessage(
                            role = "assistant",
                            content = response.content,
                            thinking = response.thinking
                        )
                    )
                }
                history.add(
                    LlmMessage(
                        role = "assistant",
                        content = response.content,
                        toolCalls = response.toolCalls
                    )
                )
                if (response.toolCalls.isEmpty()) {
                    break
                }

                for (call in response.toolCalls) {
                    val allowed = if (approvalPolicy == ToolApprovalPolicy.ALLOW_ALL) {
                        true
                    } else {
                        _state.value = _state.value.copy(statusText = "Waiting approval: ${call.name}")
                        val deferred = CompletableDeferred<Boolean>()
                        _state.value = _state.value.copy(
                            pendingApproval = PendingToolApproval(call = call, deferred = deferred)
                        )
                        deferred.await()
                    }

                    val result = if (!allowed) {
                        ToolCallResult(
                            callId = call.id,
                            toolName = call.name,
                            output = "Denied by user (Zero Trust policy).",
                            isError = true
                        )
                    } else {
                        _state.value = _state.value.copy(statusText = "Running ${call.name} in Linux…")
                        toolExecutor.execute(call)
                    }

                    appendUiMessage(
                        UiChatMessage(
                            role = "tool",
                            content = result.output,
                            toolName = call.name,
                            toolInput = call.arguments.toString(),
                            isError = result.isError
                        )
                    )
                    history.add(
                        LlmMessage(
                            role = "tool",
                            content = result.output,
                            toolCallId = call.id,
                            toolName = call.name
                        )
                    )
                }
                _state.value = _state.value.copy(statusText = "Thinking…")
                persistCurrentSession()
            }
        } catch (t: Throwable) {
            appendUiMessage(
                UiChatMessage(
                    role = "system",
                    content = "Error: ${t.message ?: t::class.java.simpleName}",
                    isError = true
                )
            )
        } finally {
            _state.value = _state.value.copy(running = false, statusText = "Idle", pendingApproval = null)
            persistCurrentSession()
        }
    }

    private fun appendUiMessage(msg: UiChatMessage) {
        _state.value = _state.value.copy(messages = _state.value.messages + msg)
    }

    private fun sessionFile(sessionId: String): File? {
        val dir = storageDir ?: return null
        if (!dir.exists()) dir.mkdirs()
        val safe = sessionId.replace(Regex("[^a-zA-Z0-9._-]"), "_")
        return File(dir, "$safe.json")
    }

    private fun persistCurrentSession() {
        val file = sessionFile(_state.value.sessionId) ?: return
        runCatching {
            val arr = JSONArray()
            for (m in _state.value.messages) {
                arr.put(
                    JSONObject()
                        .put("id", m.id)
                        .put("role", m.role)
                        .put("content", m.content)
                        .put("thinking", m.thinking)
                        .put("toolName", m.toolName ?: "")
                        .put("toolInput", m.toolInput ?: "")
                        .put("isError", m.isError)
                        .put("timestampMs", m.timestampMs)
                )
            }
            val root = JSONObject()
                .put("sessionId", _state.value.sessionId)
                .put("messages", arr)
            file.writeText(root.toString(), Charsets.UTF_8)
        }
    }
}
