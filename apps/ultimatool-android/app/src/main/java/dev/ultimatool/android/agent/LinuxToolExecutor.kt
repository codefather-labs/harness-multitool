package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import org.json.JSONArray
import org.json.JSONObject
import java.util.Base64

data class ToolSpec(
    val name: String,
    val description: String,
    val parametersSchema: JSONObject
)

data class ToolCallRequest(
    val id: String,
    val name: String,
    val arguments: JSONObject
)

data class ToolCallResult(
    val callId: String,
    val toolName: String,
    val output: String,
    val isError: Boolean
)

class LinuxToolExecutor(
    private val linux: LinuxCommandExecutor
) {
    companion object {
        const val MAX_OUTPUT_CHARS = 24_000

        fun defaultToolSpecs(): List<ToolSpec> = listOf(
            ToolSpec(
                name = "shell",
                description = "Execute a shell command inside the embedded Linux system (/bin/sh -c). Full access to installed packages (apk/apt), compilers, git, curl, and /workspace.",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("command", JSONObject().put("type", "string").put("description", "Shell command to run"))
                            .put("timeout_ms", JSONObject().put("type", "integer").put("description", "Optional timeout in ms (default 30000)"))
                    )
                    .put("required", JSONArray().put("command"))
            ),
            ToolSpec(
                name = "read_file",
                description = "Read a text file from the embedded Linux filesystem.",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("path", JSONObject().put("type", "string").put("description", "Absolute or /workspace-relative file path"))
                            .put("start_line", JSONObject().put("type", "integer").put("description", "Optional 1-based start line"))
                            .put("end_line", JSONObject().put("type", "integer").put("description", "Optional 1-based end line (inclusive)"))
                    )
                    .put("required", JSONArray().put("path"))
            ),
            ToolSpec(
                name = "write_file",
                description = "Create or overwrite a file in the embedded Linux filesystem (creating parent directories automatically).",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("path", JSONObject().put("type", "string").put("description", "File path"))
                            .put("content", JSONObject().put("type", "string").put("description", "Full file content"))
                    )
                    .put("required", JSONArray().put("path").put("content"))
            ),
            ToolSpec(
                name = "edit_file",
                description = "Replace an exact substring in a file inside the embedded Linux filesystem.",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("path", JSONObject().put("type", "string").put("description", "File path"))
                            .put("old_text", JSONObject().put("type", "string").put("description", "Exact text to replace"))
                            .put("new_text", JSONObject().put("type", "string").put("description", "Replacement text"))
                    )
                    .put("required", JSONArray().put("path").put("old_text").put("new_text"))
            ),
            ToolSpec(
                name = "list_dir",
                description = "List files and directories inside a Linux path.",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("path", JSONObject().put("type", "string").put("description", "Directory path (default /workspace)"))
                    )
            ),
            ToolSpec(
                name = "search_files",
                description = "Search for a text pattern recursively under a Linux directory using grep.",
                parametersSchema = JSONObject()
                    .put("type", "object")
                    .put(
                        "properties", JSONObject()
                            .put("pattern", JSONObject().put("type", "string").put("description", "Text or regex pattern"))
                            .put("path", JSONObject().put("type", "string").put("description", "Directory to search (default /workspace)"))
                    )
                    .put("required", JSONArray().put("pattern"))
            )
        )

        fun shellQuote(value: String): String = "'" + value.replace("'", "'\"'\"'") + "'"
    }

    suspend fun execute(call: ToolCallRequest): ToolCallResult {
        return when (call.name) {
            "shell" -> execShell(call)
            "read_file" -> execReadFile(call)
            "write_file" -> execWriteFile(call)
            "edit_file" -> execEditFile(call)
            "list_dir" -> execListDir(call)
            "search_files" -> execSearchFiles(call)
            else -> ToolCallResult(call.id, call.name, "Unknown tool: ${call.name}", isError = true)
        }
    }

    private suspend fun execShell(call: ToolCallRequest): ToolCallResult {
        val cmd = call.arguments.optString("command", "").trim()
        if (cmd.isEmpty()) {
            return ToolCallResult(call.id, call.name, "Missing required argument: command", isError = true)
        }
        val timeout = call.arguments.optLong("timeout_ms", 30_000L).coerceIn(1_000L, 300_000L)
        val res = linux.exec("mkdir -p /workspace && cd /workspace && $cmd", timeout)
        val combined = buildString {
            if (res.stdout.isNotEmpty()) append(res.stdout)
            if (res.stderr.isNotEmpty()) {
                if (isNotEmpty()) append("\n")
                append("[stderr]\n").append(res.stderr)
            }
            if (res.error != null) {
                if (isNotEmpty()) append("\n")
                append("[error] ").append(res.error)
            }
            if (isEmpty()) append("(exit code ${res.exitCode})")
        }
        return ToolCallResult(
            callId = call.id,
            toolName = call.name,
            output = truncate(combined),
            isError = !res.isSuccess
        )
    }

    private suspend fun execReadFile(call: ToolCallRequest): ToolCallResult {
        val path = resolvePath(call.arguments.optString("path", ""))
            ?: return ToolCallResult(call.id, call.name, "Missing required argument: path", isError = true)
        val start = call.arguments.optInt("start_line", 0)
        val end = call.arguments.optInt("end_line", 0)
        val cmd = if (start > 0 && end >= start) {
            "sed -n '${start},${end}p' ${shellQuote(path)}"
        } else if (start > 0) {
            "sed -n '${start},\$p' ${shellQuote(path)}"
        } else {
            "cat ${shellQuote(path)}"
        }
        val res = linux.exec(cmd, 15_000L)
        val out = if (res.isSuccess) res.stdout else (res.stderr.ifBlank { res.error ?: "read failed" })
        return ToolCallResult(call.id, call.name, truncate(out), isError = !res.isSuccess)
    }

    private suspend fun execWriteFile(call: ToolCallRequest): ToolCallResult {
        val path = resolvePath(call.arguments.optString("path", ""))
            ?: return ToolCallResult(call.id, call.name, "Missing required argument: path", isError = true)
        val content = call.arguments.optString("content", "")
        val b64 = Base64.getEncoder().encodeToString(content.toByteArray(Charsets.UTF_8))
        val qPath = shellQuote(path)
        val cmd = "mkdir -p \"$(dirname $qPath)\" && printf %s ${shellQuote(b64)} | base64 -d > $qPath"
        val res = linux.exec(cmd, 15_000L)
        val out = if (res.isSuccess) "Wrote ${content.length} chars to $path" else (res.stderr.ifBlank { res.error ?: "write failed" })
        return ToolCallResult(call.id, call.name, out, isError = !res.isSuccess)
    }

    private suspend fun execEditFile(call: ToolCallRequest): ToolCallResult {
        val path = resolvePath(call.arguments.optString("path", ""))
            ?: return ToolCallResult(call.id, call.name, "Missing required argument: path", isError = true)
        val oldText = call.arguments.optString("old_text", "")
        val newText = call.arguments.optString("new_text", "")
        if (oldText.isEmpty()) {
            return ToolCallResult(call.id, call.name, "Missing required argument: old_text", isError = true)
        }
        val readRes = linux.exec("cat ${shellQuote(path)}", 15_000L)
        if (!readRes.isSuccess) {
            return ToolCallResult(call.id, call.name, readRes.stderr.ifBlank { readRes.error ?: "file not found" }, isError = true)
        }
        if (!readRes.stdout.contains(oldText)) {
            return ToolCallResult(call.id, call.name, "old_text not found in $path", isError = true)
        }
        val updated = readRes.stdout.replace(oldText, newText)
        val b64 = Base64.getEncoder().encodeToString(updated.toByteArray(Charsets.UTF_8))
        val writeRes = linux.exec("printf %s ${shellQuote(b64)} | base64 -d > ${shellQuote(path)}", 15_000L)
        val out = if (writeRes.isSuccess) "Updated $path" else (writeRes.stderr.ifBlank { writeRes.error ?: "edit write failed" })
        return ToolCallResult(call.id, call.name, out, isError = !writeRes.isSuccess)
    }

    private suspend fun execListDir(call: ToolCallRequest): ToolCallResult {
        val path = resolvePath(call.arguments.optString("path", "/workspace").ifBlank { "/workspace" }) ?: "/workspace"
        val res = linux.exec("mkdir -p /workspace && ls -la ${shellQuote(path)}", 15_000L)
        val out = if (res.isSuccess) res.stdout else (res.stderr.ifBlank { res.error ?: "ls failed" })
        return ToolCallResult(call.id, call.name, truncate(out), isError = !res.isSuccess)
    }

    private suspend fun execSearchFiles(call: ToolCallRequest): ToolCallResult {
        val pattern = call.arguments.optString("pattern", "")
        if (pattern.isEmpty()) {
            return ToolCallResult(call.id, call.name, "Missing required argument: pattern", isError = true)
        }
        val path = resolvePath(call.arguments.optString("path", "/workspace").ifBlank { "/workspace" }) ?: "/workspace"
        val res = linux.exec("grep -rn ${shellQuote(pattern)} ${shellQuote(path)} | head -n 100", 20_000L)
        val out = when {
            res.stdout.isNotBlank() -> res.stdout
            res.exitCode == 1 -> "No matches found."
            else -> res.stderr.ifBlank { res.error ?: "search failed" }
        }
        return ToolCallResult(call.id, call.name, truncate(out), isError = !res.isSuccess && res.exitCode != 1)
    }

    private fun resolvePath(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        return if (trimmed.startsWith("/")) trimmed else "/workspace/$trimmed"
    }

    private fun truncate(text: String): String =
        if (text.length <= MAX_OUTPUT_CHARS) text
        else text.take(MAX_OUTPUT_CHARS) + "\n... [truncated ${text.length - MAX_OUTPUT_CHARS} chars]"
}
