package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import dev.ultimatool.android.linux.LinuxExecResult
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LinuxDelegateClientTest {
    @Test
    fun buildsCommandsForAllEmbeddedLinuxDelegateAdapters() {
        val agyCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.AGY, model = "gemini-4-neon-medium"),
            "check kernel"
        )
        assertTrue(agyCmd.contains("agy -p 'check kernel' --model 'gemini-4-neon-medium'"))

        val claudeCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.CLAUDE_CODE, apiKey = "sk-ant", model = "claude-sonnet-4-5"),
            "review diff"
        )
        assertTrue(claudeCmd.startsWith("ANTHROPIC_API_KEY='sk-ant' claude -p 'review diff' --output-format json"))

        val codexCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.CODEX, model = "o4-mini"),
            "run tests"
        )
        assertTrue(codexCmd.contains("codex exec 'run tests' -m 'o4-mini'"))

        val geminiCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.GEMINI_CLI, model = "gemini-2.5-pro"),
            "explain"
        )
        assertTrue(geminiCmd.contains("gemini -p 'explain' -m 'gemini-2.5-pro'"))

        val openCodeCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.OPENCODE),
            "status"
        )
        assertTrue(openCodeCmd.contains("opencode run 'status'"))

        val multitoolCmd = LinuxDelegateClient.buildDelegateCommand(
            ProviderConfig(ProviderKind.MULTITOOL),
            "hello"
        )
        assertTrue(multitoolCmd.contains("multitool run 'hello'"))
    }

    @Test
    fun hybridClientRoutesDirectApisToHttpAndLinuxDelegatesToKernelExec() = runTest {
        var httpCalls = 0
        var linuxCalls = 0
        val fakeHttp = object : LlmClient {
            override suspend fun complete(
                config: ProviderConfig,
                systemPrompt: String,
                messages: List<LlmMessage>,
                tools: List<ToolSpec>
            ): LlmResponse {
                httpCalls++
                return LlmResponse("http-ok:${config.kind.id}")
            }
        }
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                linuxCalls++
                return LinuxExecResult("1", """{"result":"delegate-ok","thinking":"planned"}""", "", 0)
            }
        }
        val hybrid = HybridLlmClient(fakeHttp, LinuxDelegateClient(fakeLinux))

        val r1 = hybrid.complete(ProviderConfig(ProviderKind.GEMINI), "sys", listOf(LlmMessage("user", "hi")), emptyList())
        assertEquals("http-ok:gemini", r1.content)
        assertEquals(1, httpCalls)
        assertEquals(0, linuxCalls)

        val r2 = hybrid.complete(ProviderConfig(ProviderKind.CLAUDE_CODE), "sys", listOf(LlmMessage("user", "hi")), emptyList())
        assertEquals("delegate-ok", r2.content)
        assertEquals("planned", r2.thinking)
        assertEquals(1, linuxCalls)
    }
}
