package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import dev.ultimatool.android.linux.LinuxExecResult
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files

class LocalDaemonEngineTest {
    @Test
    fun multiStepToolLoopExecutesInLinuxAndPersistsSession() = runTest {
        val tempDir = Files.createTempDirectory("ultimatool-sessions").toFile()
        var turn = 0
        val fakeLlm = object : LlmClient {
            override suspend fun complete(
                config: ProviderConfig,
                systemPrompt: String,
                messages: List<LlmMessage>,
                tools: List<ToolSpec>
            ): LlmResponse {
                turn++
                return if (turn == 1) {
                    LlmResponse(
                        content = "Running uname…",
                        toolCalls = listOf(ToolCallRequest("t1", "shell", JSONObject().put("command", "uname -r")))
                    )
                } else {
                    val toolOut = messages.last().content
                    LlmResponse(content = "Kernel is $toolOut")
                }
            }
        }
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult =
                LinuxExecResult("r1", "7.3.8-unkernel", "", 0)
        }

        val engine = LocalDaemonEngine(fakeLlm, LinuxToolExecutor(fakeLinux), storageDir = tempDir)
        val sessId = engine.newSession()
        engine.sendUserMessage("what kernel?", ProviderConfig(), ToolApprovalPolicy.ALLOW_ALL)

        val msgs = engine.state.value.messages
        assertTrue(msgs.any { it.role == "tool" && it.content.contains("7.3.8-unkernel") })
        assertTrue(msgs.any { it.role == "assistant" && it.content.contains("Kernel is 7.3.8-unkernel") })

        // Verify persistence round-trip
        val engine2 = LocalDaemonEngine(fakeLlm, LinuxToolExecutor(fakeLinux), storageDir = tempDir)
        assertEquals(1, engine2.listSessions().size)
        engine2.loadSession(sessId)
        assertEquals(msgs.size, engine2.state.value.messages.size)
    }

    @Test
    fun zeroTrustApprovalGateBlocksDeniedToolCall() = runTest {
        var executed = false
        var turn = 0
        val fakeLlm = object : LlmClient {
            override suspend fun complete(
                config: ProviderConfig,
                systemPrompt: String,
                messages: List<LlmMessage>,
                tools: List<ToolSpec>
            ): LlmResponse {
                turn++
                return if (turn == 1) {
                    LlmResponse(
                        content = "",
                        toolCalls = listOf(ToolCallRequest("t1", "shell", JSONObject().put("command", "rm -rf /tmp/x")))
                    )
                } else {
                    LlmResponse(content = "Understood, command was denied.")
                }
            }
        }
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                executed = true
                return LinuxExecResult("r1", "", "", 0)
            }
        }

        val engine = LocalDaemonEngine(fakeLlm, LinuxToolExecutor(fakeLinux))
        val job = launch {
            engine.sendUserMessage("delete it", ProviderConfig(), ToolApprovalPolicy.ASK_EVERY_CALL)
        }
        while (engine.state.value.pendingApproval == null) {
            delay(5)
        }
        engine.resolveApproval(approved = false)
        job.join()

        assertTrue(!executed)
        assertTrue(engine.state.value.messages.any { it.role == "tool" && it.isError && it.content.contains("Denied by user") })
    }
}
