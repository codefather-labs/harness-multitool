package dev.ultimatool.android.agent

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID

enum class ProviderKind(
    val id: String,
    val label: String,
    val defaultBaseUrl: String,
    val defaultModel: String,
    val isLinuxDelegate: Boolean = false,
    val cliBinary: String? = null,
    val installCommand: String? = null,
    val loginCommand: String? = null
) {
    // Direct HTTP APIs
    OLLAMA("ollama", "Ollama", "http://192.168.0.102:11434", "qwen2.5-coder:14b"),
    ANTHROPIC("anthropic", "Anthropic", "https://api.anthropic.com", "claude-sonnet-4-5"),
    OPENAI("openai", "OpenAI", "https://api.openai.com/v1", "gpt-4o-mini"),
    GEMINI("gemini", "Gemini API", "https://generativelanguage.googleapis.com", "gemini-2.5-flash"),
    OPENROUTER("openrouter", "OpenRouter", "https://openrouter.ai/api/v1", "anthropic/claude-sonnet-4.5"),
    DEEPSEEK("deepseek", "DeepSeek", "https://api.deepseek.com/v1", "deepseek-chat"),
    CUSTOM_OPENAI("custom-openai", "Custom OpenAI", "http://127.0.0.1:8080/v1", "default"),

    // Embedded Linux CLI Delegate Adapters (run inside embedded Linux 7.3+ kernel)
    AGY(
        id = "agy",
        label = "Antigravity (agy)",
        defaultBaseUrl = "linux://agy",
        defaultModel = "gemini-4-neon-medium",
        isLinuxDelegate = true,
        cliBinary = "agy",
        installCommand = "curl -fsSL --retry 3 --retry-delay 2 https://antigravity.google/cli/install.sh | bash && export PATH=\"\$HOME/.local/bin:\$PATH\" && agy --version",
        loginCommand = "export PATH=\"\$HOME/.local/bin:\$PATH\" && agy login --no-browser"
    ),
    CLAUDE_CODE(
        id = "claude-code",
        label = "Claude Code",
        defaultBaseUrl = "linux://claude",
        defaultModel = "claude-sonnet-4-5",
        isLinuxDelegate = true,
        cliBinary = "claude",
        installCommand = "export NPM_CONFIG_PREFIX=\"\$HOME/.local\" PATH=\"\$HOME/.local/bin:\$PATH\" && npm i -g --no-audit --no-fund @anthropic-ai/claude-code",
        loginCommand = "export PATH=\"\$HOME/.local/bin:\$PATH\" && claude login"
    ),
    CODEX(
        id = "codex",
        label = "Codex CLI",
        defaultBaseUrl = "linux://codex",
        defaultModel = "o4-mini",
        isLinuxDelegate = true,
        cliBinary = "codex",
        installCommand = "export NPM_CONFIG_PREFIX=\"\$HOME/.local\" PATH=\"\$HOME/.local/bin:\$PATH\" && npm i -g --no-audit --no-fund @openai/codex",
        loginCommand = "export PATH=\"\$HOME/.local/bin:\$PATH\" && codex login"
    ),
    OPENCODE(
        id = "opencode",
        label = "OpenCode",
        defaultBaseUrl = "linux://opencode",
        defaultModel = "default",
        isLinuxDelegate = true,
        cliBinary = "opencode",
        installCommand = "export NPM_CONFIG_PREFIX=\"\$HOME/.local\" PATH=\"\$HOME/.local/bin:\$PATH\" && npm i -g --no-audit --no-fund opencode-ai",
        loginCommand = "export PATH=\"\$HOME/.local/bin:\$PATH\" && opencode auth login"
    ),
    GEMINI_CLI(
        id = "gemini-cli",
        label = "Gemini CLI",
        defaultBaseUrl = "linux://gemini",
        defaultModel = "gemini-2.5-pro",
        isLinuxDelegate = true,
        cliBinary = "gemini",
        installCommand = "export NPM_CONFIG_PREFIX=\"\$HOME/.local\" PATH=\"\$HOME/.local/bin:\$PATH\" && npm i -g --no-audit --no-fund @google/gemini-cli",
        loginCommand = "export PATH=\"\$HOME/.local/bin:\$PATH\" && gemini"
    );

    companion object {
        val DIRECT_APIS: List<ProviderKind> = entries.filter { !it.isLinuxDelegate }
        val LINUX_DELEGATES: List<ProviderKind> = entries.filter { it.isLinuxDelegate }

        fun fromId(id: String): ProviderKind =
            entries.firstOrNull { it.id.equals(id, ignoreCase = true) } ?: OLLAMA
    }
}

data class ProviderConfig(
    val kind: ProviderKind = ProviderKind.OLLAMA,
    val baseUrl: String = ProviderKind.OLLAMA.defaultBaseUrl,
    val apiKey: String = "",
    val model: String = ProviderKind.OLLAMA.defaultModel
)

data class LlmMessage(
    val role: String, // "system" | "user" | "assistant" | "tool"
    val content: String = "",
    val toolCalls: List<ToolCallRequest> = emptyList(),
    val toolCallId: String? = null,
    val toolName: String? = null
)

data class LlmResponse(
    val content: String,
    val thinking: String = "",
    val toolCalls: List<ToolCallRequest> = emptyList()
)

interface LlmClient {
    suspend fun complete(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse
}

class HybridLlmClient(
    private val httpClient: LlmClient = HttpProviderClient(),
    private val delegateClient: LlmClient
) : LlmClient {
    override suspend fun complete(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse = if (config.kind.isLinuxDelegate) {
        delegateClient.complete(config, systemPrompt, messages, tools)
    } else {
        httpClient.complete(config, systemPrompt, messages, tools)
    }
}

class HttpProviderClient : LlmClient {
    override suspend fun complete(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse = withContext(Dispatchers.IO) {
        when (config.kind) {
            ProviderKind.OLLAMA -> callOllama(config, systemPrompt, messages, tools)
            ProviderKind.OPENAI,
            ProviderKind.OPENROUTER,
            ProviderKind.DEEPSEEK,
            ProviderKind.CUSTOM_OPENAI -> callOpenAi(config, systemPrompt, messages, tools)
            ProviderKind.ANTHROPIC -> callAnthropic(config, systemPrompt, messages, tools)
            ProviderKind.GEMINI -> callGemini(config, systemPrompt, messages, tools)
            else -> throw IllegalStateException("${config.kind.label} is an embedded Linux CLI adapter; use HybridLlmClient.")
        }
    }

    private fun callOllama(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse {
        val base = config.baseUrl.trim().trimEnd('/').removeSuffix("/v1").removeSuffix("/api")
        val body = buildOllamaRequestBody(config.model, systemPrompt, messages, tools)
        val headers = mutableMapOf("Content-Type" to "application/json")
        if (config.apiKey.isNotBlank()) {
            headers["Authorization"] = "Bearer ${config.apiKey.trim()}"
        }
        val raw = postJson("$base/api/chat", headers, body.toString())
        return parseOllamaResponse(raw)
    }

    private fun callOpenAi(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse {
        val base = config.baseUrl.trim().trimEnd('/')
        val url = if (base.endsWith("/chat/completions")) base else "$base/chat/completions"
        val body = buildOpenAiRequestBody(config.model, systemPrompt, messages, tools)
        val headers = mutableMapOf("Content-Type" to "application/json")
        if (config.apiKey.isNotBlank()) {
            headers["Authorization"] = "Bearer ${config.apiKey.trim()}"
        }
        if (config.kind == ProviderKind.OPENROUTER) {
            headers["HTTP-Referer"] = "https://ultimatool.dev"
            headers["X-Title"] = "Harness Ultimatool Android"
        }
        val raw = postJson(url, headers, body.toString())
        return parseOpenAiResponse(raw)
    }

    private fun callAnthropic(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse {
        val base = config.baseUrl.trim().trimEnd('/')
        val body = buildAnthropicRequestBody(config.model, systemPrompt, messages, tools)
        val headers = mapOf(
            "Content-Type" to "application/json",
            "x-api-key" to config.apiKey.trim(),
            "anthropic-version" to "2023-06-01"
        )
        val raw = postJson("$base/v1/messages", headers, body.toString())
        return parseAnthropicResponse(raw)
    }

    private fun callGemini(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse {
        val base = config.baseUrl.trim().trimEnd('/')
        val body = buildGeminiRequestBody(systemPrompt, messages, tools)
        val url = "$base/v1beta/models/${config.model}:generateContent?key=${config.apiKey.trim()}"
        val raw = postJson(url, mapOf("Content-Type" to "application/json"), body.toString())
        return parseGeminiResponse(raw)
    }

    private fun postJson(urlStr: String, headers: Map<String, String>, jsonBody: String): String {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = 20_000
            readTimeout = 180_000
            doOutput = true
            headers.forEach { (k, v) -> setRequestProperty(k, v) }
        }
        try {
            conn.outputStream.use { it.write(jsonBody.toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val responseText = stream?.use {
                BufferedReader(InputStreamReader(it, Charsets.UTF_8)).readText()
            }.orEmpty()
            if (code !in 200..299) {
                throw IllegalStateException("HTTP $code from $urlStr: ${responseText.take(400)}")
            }
            return responseText
        } finally {
            conn.disconnect()
        }
    }

    companion object {
        fun buildOllamaRequestBody(
            model: String,
            systemPrompt: String,
            messages: List<LlmMessage>,
            tools: List<ToolSpec>
        ): JSONObject {
            val msgs = JSONArray()
            if (systemPrompt.isNotBlank()) {
                msgs.put(JSONObject().put("role", "system").put("content", systemPrompt))
            }
            for (m in messages) {
                val obj = JSONObject().put("role", m.role).put("content", m.content)
                if (m.toolCalls.isNotEmpty()) {
                    val tcArr = JSONArray()
                    for (tc in m.toolCalls) {
                        tcArr.put(
                            JSONObject()
                                .put("id", tc.id)
                                .put("type", "function")
                                .put(
                                    "function", JSONObject()
                                        .put("name", tc.name)
                                        .put("arguments", tc.arguments)
                                )
                        )
                    }
                    obj.put("tool_calls", tcArr)
                }
                if (m.role == "tool") {
                    m.toolName?.let { obj.put("tool_name", it) }
                    m.toolCallId?.let { obj.put("tool_call_id", it) }
                }
                msgs.put(obj)
            }
            val body = JSONObject()
                .put("model", model)
                .put("stream", false)
                .put("messages", msgs)
            if (tools.isNotEmpty()) {
                val tArr = JSONArray()
                for (t in tools) {
                    tArr.put(
                        JSONObject()
                            .put("type", "function")
                            .put(
                                "function", JSONObject()
                                    .put("name", t.name)
                                    .put("description", t.description)
                                    .put("parameters", t.parametersSchema)
                            )
                    )
                }
                body.put("tools", tArr)
            }
            return body
        }

        fun parseOllamaResponse(raw: String): LlmResponse {
            val obj = JSONObject(raw)
            val msg = obj.optJSONObject("message") ?: JSONObject()
            val content = msg.optString("content", "")
            val thinking = msg.optString("thinking", "")
            val calls = mutableListOf<ToolCallRequest>()
            val tcArr = msg.optJSONArray("tool_calls")
            if (tcArr != null) {
                for (i in 0 until tcArr.length()) {
                    val tc = tcArr.optJSONObject(i) ?: continue
                    val fn = tc.optJSONObject("function") ?: continue
                    val name = fn.optString("name", "")
                    if (name.isEmpty()) continue
                    val argsRaw = fn.opt("arguments")
                    val args = when (argsRaw) {
                        is JSONObject -> argsRaw
                        is String -> runCatching { JSONObject(argsRaw) }.getOrDefault(JSONObject())
                        else -> JSONObject()
                    }
                    val id = tc.optString("id", "").ifBlank { "tc-${UUID.randomUUID()}" }
                    calls.add(ToolCallRequest(id = id, name = name, arguments = args))
                }
            }
            return LlmResponse(content = content, thinking = thinking, toolCalls = calls)
        }

        fun buildOpenAiRequestBody(
            model: String,
            systemPrompt: String,
            messages: List<LlmMessage>,
            tools: List<ToolSpec>
        ): JSONObject {
            val msgs = JSONArray()
            if (systemPrompt.isNotBlank()) {
                msgs.put(JSONObject().put("role", "system").put("content", systemPrompt))
            }
            for (m in messages) {
                val obj = JSONObject().put("role", m.role).put("content", m.content)
                if (m.toolCalls.isNotEmpty()) {
                    val tcArr = JSONArray()
                    for (tc in m.toolCalls) {
                        tcArr.put(
                            JSONObject()
                                .put("id", tc.id)
                                .put("type", "function")
                                .put(
                                    "function", JSONObject()
                                        .put("name", tc.name)
                                        .put("arguments", tc.arguments.toString())
                                )
                        )
                    }
                    obj.put("tool_calls", tcArr)
                }
                if (m.role == "tool" && m.toolCallId != null) {
                    obj.put("tool_call_id", m.toolCallId)
                }
                msgs.put(obj)
            }
            val body = JSONObject().put("model", model).put("messages", msgs)
            if (tools.isNotEmpty()) {
                val tArr = JSONArray()
                for (t in tools) {
                    tArr.put(
                        JSONObject()
                            .put("type", "function")
                            .put(
                                "function", JSONObject()
                                    .put("name", t.name)
                                    .put("description", t.description)
                                    .put("parameters", t.parametersSchema)
                            )
                    )
                }
                body.put("tools", tArr)
            }
            return body
        }

        fun parseOpenAiResponse(raw: String): LlmResponse {
            val obj = JSONObject(raw)
            val msg = obj.optJSONArray("choices")?.optJSONObject(0)?.optJSONObject("message") ?: JSONObject()
            val content = if (msg.isNull("content")) "" else msg.optString("content", "")
            val calls = mutableListOf<ToolCallRequest>()
            val tcArr = msg.optJSONArray("tool_calls")
            if (tcArr != null) {
                for (i in 0 until tcArr.length()) {
                    val tc = tcArr.optJSONObject(i) ?: continue
                    val fn = tc.optJSONObject("function") ?: continue
                    val name = fn.optString("name", "")
                    if (name.isEmpty()) continue
                    val args = runCatching { JSONObject(fn.optString("arguments", "{}")) }.getOrDefault(JSONObject())
                    val id = tc.optString("id", "").ifBlank { "tc-${UUID.randomUUID()}" }
                    calls.add(ToolCallRequest(id = id, name = name, arguments = args))
                }
            }
            return LlmResponse(content = content, toolCalls = calls)
        }

        fun buildAnthropicRequestBody(
            model: String,
            systemPrompt: String,
            messages: List<LlmMessage>,
            tools: List<ToolSpec>
        ): JSONObject {
            val msgs = JSONArray()
            for (m in messages) {
                when (m.role) {
                    "user" -> msgs.put(JSONObject().put("role", "user").put("content", m.content))
                    "assistant" -> {
                        val blocks = JSONArray()
                        if (m.content.isNotBlank()) {
                            blocks.put(JSONObject().put("type", "text").put("text", m.content))
                        }
                        for (tc in m.toolCalls) {
                            blocks.put(
                                JSONObject()
                                    .put("type", "tool_use")
                                    .put("id", tc.id)
                                    .put("name", tc.name)
                                    .put("input", tc.arguments)
                            )
                        }
                        msgs.put(JSONObject().put("role", "assistant").put("content", blocks))
                    }
                    "tool" -> {
                        val blocks = JSONArray().put(
                            JSONObject()
                                .put("type", "tool_result")
                                .put("tool_use_id", m.toolCallId ?: "")
                                .put("content", m.content)
                        )
                        msgs.put(JSONObject().put("role", "user").put("content", blocks))
                    }
                }
            }
            val body = JSONObject()
                .put("model", model)
                .put("max_tokens", 4096)
                .put("messages", msgs)
            if (systemPrompt.isNotBlank()) body.put("system", systemPrompt)
            if (tools.isNotEmpty()) {
                val tArr = JSONArray()
                for (t in tools) {
                    tArr.put(
                        JSONObject()
                            .put("name", t.name)
                            .put("description", t.description)
                            .put("input_schema", t.parametersSchema)
                    )
                }
                body.put("tools", tArr)
            }
            return body
        }

        fun parseAnthropicResponse(raw: String): LlmResponse {
            val obj = JSONObject(raw)
            val blocks = obj.optJSONArray("content") ?: JSONArray()
            val text = StringBuilder()
            val calls = mutableListOf<ToolCallRequest>()
            for (i in 0 until blocks.length()) {
                val b = blocks.optJSONObject(i) ?: continue
                when (b.optString("type")) {
                    "text" -> text.append(b.optString("text", ""))
                    "tool_use" -> {
                        val id = b.optString("id", "").ifBlank { "tc-${UUID.randomUUID()}" }
                        val name = b.optString("name", "")
                        val input = b.optJSONObject("input") ?: JSONObject()
                        if (name.isNotEmpty()) calls.add(ToolCallRequest(id, name, input))
                    }
                }
            }
            return LlmResponse(content = text.toString(), toolCalls = calls)
        }

        fun buildGeminiRequestBody(
            systemPrompt: String,
            messages: List<LlmMessage>,
            tools: List<ToolSpec>
        ): JSONObject {
            val contents = JSONArray()
            for (m in messages) {
                val role = if (m.role == "assistant") "model" else "user"
                val parts = JSONArray()
                if (m.role == "tool") {
                    parts.put(
                        JSONObject().put(
                            "functionResponse", JSONObject()
                                .put("name", m.toolName ?: "tool")
                                .put("response", JSONObject().put("result", m.content))
                        )
                    )
                } else {
                    if (m.content.isNotBlank()) parts.put(JSONObject().put("text", m.content))
                    for (tc in m.toolCalls) {
                        parts.put(
                            JSONObject().put(
                                "functionCall", JSONObject()
                                    .put("name", tc.name)
                                    .put("args", tc.arguments)
                            )
                        )
                    }
                }
                contents.put(JSONObject().put("role", role).put("parts", parts))
            }
            val body = JSONObject().put("contents", contents)
            if (systemPrompt.isNotBlank()) {
                body.put(
                    "systemInstruction",
                    JSONObject().put("parts", JSONArray().put(JSONObject().put("text", systemPrompt)))
                )
            }
            if (tools.isNotEmpty()) {
                val decls = JSONArray()
                for (t in tools) {
                    decls.put(
                        JSONObject()
                            .put("name", t.name)
                            .put("description", t.description)
                            .put("parameters", t.parametersSchema)
                    )
                }
                body.put("tools", JSONArray().put(JSONObject().put("functionDeclarations", decls)))
            }
            return body
        }

        fun parseGeminiResponse(raw: String): LlmResponse {
            val obj = JSONObject(raw)
            val parts = obj.optJSONArray("candidates")
                ?.optJSONObject(0)
                ?.optJSONObject("content")
                ?.optJSONArray("parts") ?: JSONArray()
            val text = StringBuilder()
            val calls = mutableListOf<ToolCallRequest>()
            for (i in 0 until parts.length()) {
                val p = parts.optJSONObject(i) ?: continue
                if (p.has("text")) text.append(p.optString("text", ""))
                val fc = p.optJSONObject("functionCall")
                if (fc != null) {
                    val name = fc.optString("name", "")
                    val args = fc.optJSONObject("args") ?: JSONObject()
                    if (name.isNotEmpty()) {
                        calls.add(ToolCallRequest("tc-${UUID.randomUUID()}", name, args))
                    }
                }
            }
            return LlmResponse(content = text.toString(), toolCalls = calls)
        }
    }
}
