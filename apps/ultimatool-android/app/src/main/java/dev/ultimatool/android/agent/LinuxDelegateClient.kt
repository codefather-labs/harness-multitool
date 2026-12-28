package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import org.json.JSONObject

data class AdapterAuthStatus(
    val providerId: String,
    val installed: Boolean = false,
    val signedIn: Boolean = false,
    val accountSummary: String? = null,
    val quotaSummary: String? = null,
    val checking: Boolean = false
)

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
        val qBin = LinuxToolExecutor.shellQuote(bin)
        val res = linux.exec(
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; [ -x \"\$HOME/.local/bin/\"$qBin ] && printf '%s\\n' \"\$HOME/.local/bin/\"$qBin || command -v $qBin",
            timeoutMs = 5_000L
        )
        return res.isSuccess && res.stdout.isNotBlank()
    }

    suspend fun probeAdapterAuth(kind: ProviderKind): AdapterAuthStatus {
        val bin = kind.cliBinary ?: return AdapterAuthStatus(providerId = kind.id)
        val installed = isAdapterInstalled(kind)
        if (!installed) {
            return AdapterAuthStatus(providerId = kind.id, installed = false, signedIn = false)
        }
        return when (kind) {
            ProviderKind.AGY -> {
                val statusRes = linux.exec(
                    "export PATH=\"\$HOME/.local/bin:\$PATH\"; agy login --status 2>&1",
                    timeoutMs = 18_000L
                )
                val parsed = parseAgyLoginStatus(statusRes.isSuccess, statusRes.stdout + "\n" + statusRes.stderr)
                    .copy(installed = true)
                val quota = if (parsed.signedIn) {
                    val uRes = linux.exec(
                        "export PATH=\"\$HOME/.local/bin:\$PATH\"; agy usage 2>&1",
                        timeoutMs = 12_000L
                    )
                    if (uRes.isSuccess) parseAgyUsageSummary(uRes.stdout) else null
                } else {
                    null
                }
                parsed.copy(quotaSummary = quota)
            }
            ProviderKind.CLAUDE_CODE -> {
                val res = linux.exec(
                    "export PATH=\"\$HOME/.local/bin:\$PATH\"; claude auth status 2>&1 || test -f \"\$HOME/.claude/.credentials.json\"",
                    timeoutMs = 8_000L
                )
                val out = res.stdout.trim()
                val signed = res.isSuccess && !out.contains("not logged", ignoreCase = true)
                AdapterAuthStatus(
                    providerId = kind.id,
                    installed = true,
                    signedIn = signed,
                    accountSummary = if (signed) out.lines().firstOrNull { it.isNotBlank() }?.take(120) ?: "Signed in" else null
                )
            }
            ProviderKind.CODEX -> {
                val res = linux.exec(
                    "export PATH=\"\$HOME/.local/bin:\$PATH\"; codex login status 2>&1 || test -f \"\$HOME/.codex/auth.json\"",
                    timeoutMs = 8_000L
                )
                val out = res.stdout.trim()
                val signed = res.isSuccess && !out.contains("not logged", ignoreCase = true)
                AdapterAuthStatus(
                    providerId = kind.id,
                    installed = true,
                    signedIn = signed,
                    accountSummary = if (signed) out.lines().firstOrNull { it.isNotBlank() }?.take(120) ?: "Signed in" else null
                )
            }
            ProviderKind.GEMINI_CLI -> {
                val res = linux.exec("test -f \"\$HOME/.gemini/oauth_creds.json\"", timeoutMs = 5_000L)
                AdapterAuthStatus(
                    providerId = kind.id,
                    installed = true,
                    signedIn = res.isSuccess,
                    accountSummary = if (res.isSuccess) "Google OAuth active" else null
                )
            }
            else -> AdapterAuthStatus(providerId = kind.id, installed = true, signedIn = false)
        }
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
        val res = linux.exec(
            "export PATH=\"\$HOME/.local/bin:\$PATH\"; mkdir -p \"\$HOME/workspace\" && cd \"\$HOME/workspace\" && $cmd",
            timeoutMs = 120_000L
        )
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
                    "${envPrefix}agy -p $qPrompt --output-format json --no-server --dangerously-skip-permissions" +
                        if (model.isNotEmpty() && model != "default") " --model $qModel" else ""
                ProviderKind.CLAUDE_CODE ->
                    "${envPrefix}claude -p $qPrompt --output-format json" +
                        if (model.isNotEmpty() && model != "default") " --model $qModel" else ""
                ProviderKind.CODEX ->
                    "${envPrefix}codex exec $qPrompt" +
                        if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                ProviderKind.OPENCODE ->
                    "${envPrefix}opencode run $qPrompt" +
                        if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                ProviderKind.GEMINI_CLI ->
                    "${envPrefix}gemini -p $qPrompt" +
                        if (model.isNotEmpty() && model != "default") " -m $qModel" else ""
                else -> throw IllegalArgumentException("Not a Linux delegate adapter: ${config.kind}")
            }
        }

        fun parseDelegateOutput(kind: ProviderKind, rawStdout: String): LlmResponse {
            val trimmed = rawStdout.trim()
            if (trimmed.isEmpty()) return LlmResponse(content = "(empty response from ${kind.label})")
            // Look for the last JSON object line (agy / claude may emit notices before JSON)
            val jsonCandidate = if (trimmed.startsWith("{")) {
                trimmed
            } else {
                trimmed.lines().lastOrNull { it.trim().startsWith("{") }?.trim()
            }
            if (jsonCandidate != null) {
                runCatching {
                    val obj = JSONObject(jsonCandidate)
                    val result = obj.optString("response", "")
                        .ifBlank { obj.optString("result", "") }
                        .ifBlank { obj.optString("content", "") }
                        .ifBlank { obj.optString("text", "") }
                        .ifBlank { obj.optString("message", "") }
                    if (result.isNotBlank()) {
                        return LlmResponse(
                            content = result.trim(),
                            thinking = obj.optString("thinking", "")
                        )
                    }
                }
            }
            return LlmResponse(content = trimmed)
        }

        fun parseAgyLoginStatus(ok: Boolean, rawOutput: String): AdapterAuthStatus {
            val clean = rawOutput.replace(Regex("\\x1B\\[[0-9;?]*[ -/]*[@-~]"), "").trim()
            val signedLine = clean.lines().firstOrNull {
                it.contains("Signed in as", ignoreCase = true) || it.contains("@")
            }?.trim()
            val signedIn = ok && signedLine != null && !clean.contains("Not signed in", ignoreCase = true)
            val summary = signedLine
                ?.removePrefix("Signed in as ")
                ?.trimEnd('.')
                ?.ifBlank { null }
            return AdapterAuthStatus(
                providerId = ProviderKind.AGY.id,
                installed = true,
                signedIn = signedIn,
                accountSummary = if (signedIn) summary else null
            )
        }

        fun parseAgyUsageSummary(rawOutput: String): String? {
            val clean = rawOutput
                .replace(Regex("\\x1B\\[[0-9;?]*[ -/]*[@-~]"), "")
                .replace("\r", "\n")
            val lines = clean.lines()
                .map { it.trim() }
                .filter {
                    it.contains("Limit Remaining", ignoreCase = true) ||
                        it.contains("%")
                }
                .take(4)
            return if (lines.isEmpty()) null else lines.joinToString("\n")
        }
    }
}
