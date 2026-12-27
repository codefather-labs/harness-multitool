package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import org.json.JSONObject

/**
 * Executes Multitool/Ultimatool CLI delegate adapters (`agy`, `claude-code`, `codex`,
 * `opencode`, `gemini-cli`, `multitool`) directly inside the embedded Linux 7.3+ kernel
 * via [LinuxCommandExecutor.exec].
 */
class LinuxDelegateClient(
    private val linux: LinuxCommandExecutor
) : LlmClient {
    suspend fun isAdapterInstalled(kind: ProviderKind): Boolean {
        val bin = kind.cliBinary ?: return false
        val res = linux.exec("export PATH=\"\$HOME/.local/bin:\$PATH\"; command -v ${LinuxToolExecutor.shellQuote(bin)}", timeoutMs = 5_000L)
        return res.isSuccess && res.stdout.isNotBlank()
    }

    override suspend fun complete(
        config: ProviderConfig,
        systemPrompt: String,
        messages: List<LlmMessage>,
        tools: List<ToolSpec>
    ): LlmResponse {
        val bin = config.kind.cliBinary
        if (bin != null && !isAdapterInstalled(config.kind)) {
            val installHint = config.kind.installCommand?.let { "Run in Terminal: `$it`" } ?: ""
            throw IllegalStateException(
                "${config.kind.label} CLI (`$bin`) is not installed in embedded Linux yet. $installHint " +
                    "(Or select a Direct HTTP API like Gemini API / Ollama / OpenAI / Anthropic in Settings → CORE.)"
            )
        }
        val prompt = buildLatestPrompt(messages)
        val cmd = buildDelegateCommand(config, prompt)
        val res = linux.exec("export PATH=\"\$HOME/.local/bin:\$PATH\"; mkdir -p /workspace && cd /workspace && $cmd", timeoutMs = 120_000L)
        if (!res.isSuccess) {
            val detail = res.stderr.ifBlank { res.error ?: res.stdout.ifBlank { "exit ${res.exitCode}" } }
            val hint = config.kind.installCommand?.let { "\nInstall in Terminal tab: `$it`" }.orEmpty()
            throw IllegalStateException("${config.kind.label} failed: ${detail.trim()}$hint")
        }
        return parseDelegateOutput(config.kind, res.stdout)
    }

    companion object {
        fun buildLatestPrompt(messages: List<LlmMessage>): String {
            val lastUser = messages.lastOrNull { it.role == "user" }?.content?.trim().orEmpty()
            return if (lastUser.isNotEmpty()) lastUser else messages.lastOrNull()?.content.orEmpty()
        }

        fun buildDelegateCommand(config: ProviderConfig, prompt: String): String {
            val qPrompt = LinuxToolExecutor.shellQuote(prompt)
            val model = config.model.trim()
            val qModel = LinuxToolExecutor.shellQuote(model)
            val envPrefix = if (config.apiKey.isNotBlank()) {
                val qKey = LinuxToolExecutor.shellQuote(config.apiKey.trim())
                when (config.kind) {
                    ProviderKind.CLAUDE_CODE -> "ANTHROPIC_API_KEY=$qKey "
                    ProviderKind.CODEX -> "OPENAI_API_KEY=$qKey "
                    ProviderKind.GEMINI_CLI, ProviderKind.AGY -> "GEMINI_API_KEY=$qKey "
                    else -> ""
                }
            } else {
                ""
            }
            return when (config.kind) {
                ProviderKind.AGY ->
                    "${envPrefix}agy -p $qPrompt --output-format json" + if (model.isNotEmpty() && model != "default") " --model $qModel" else ""
                ProviderKind.CLAUDE_CODE ->
                    "${envPrefix}claude -p $qPrompt --output-format json" + if (model.isNotEmpty() && model != "default") " --model $qModel" else ""
                ProviderKind.CODEX ->
                    "${envPrefix}codex exec $qPrompt" + if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                ProviderKind.OPENCODE ->
                    "${envPrefix}opencode run $qPrompt" + if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                ProviderKind.GEMINI_CLI ->
                    "${envPrefix}gemini -p $qPrompt" + if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                else -> throw IllegalArgumentException("Not a Linux delegate adapter: ${config.kind}")
            }
        }

        fun parseDelegateOutput(kind: ProviderKind, rawStdout: String): LlmResponse {
            val trimmed = rawStdout.trim()
            if (trimmed.isEmpty()) return LlmResponse(content = "(empty response from ${kind.label})")
            if (trimmed.startsWith("{")) {
                runCatching {
                    val obj = JSONObject(trimmed)
                    val result = obj.optString("result", "")
                        .ifBlank { obj.optString("content", "") }
                        .ifBlank { obj.optString("text", "") }
                    if (result.isNotBlank()) {
                        return LlmResponse(
                            content = result,
                            thinking = obj.optString("thinking", "")
                        )
                    }
                }
            }
            return LlmResponse(content = trimmed)
        }
    }
}
