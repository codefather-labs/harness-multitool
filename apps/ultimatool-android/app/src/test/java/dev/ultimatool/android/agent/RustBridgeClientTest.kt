package dev.ultimatool.android.agent

import dev.ultimatool.android.linux.LinuxCommandExecutor
import dev.ultimatool.android.linux.LinuxExecResult
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RustBridgeClientTest {
    @Test
    fun checksHealthAndParsesAuthorizedModelsJournalGraphAndEvents() = runTest {
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                return when {
                    command.contains("/health") -> LinuxExecResult(
                        "1",
                        """{"ok":true,"version":"0.1.31","daemon_connected":true}""",
                        "",
                        0
                    )
                    command.contains("/rpc") -> {
                        // Decode base64 payload from printf %s '<b64>'
                        val b64 = Regex("printf %s '([^']+)'").find(command)?.groupValues?.get(1).orEmpty()
                        val reqJson = String(java.util.Base64.getDecoder().decode(b64), Charsets.UTF_8)
                        val op = org.json.JSONObject(reqJson).optString("op")
                        val resp = when (op) {
                            "authorized_models" -> """{"ok":true,"data":{"adapters":[{"id":"agy","label":"Antigravity","authorized":true,"account":"v@gmail.com","models":["gemini-4-neon-medium","gemini-4-neon-high"]}]}}"""
                            "journal_browse" -> """{"ok":true,"data":{"entries":[{"id":42,"category":"todo","body":"Ship Rust bridge","flags":["todo"],"open":true}]}}"""
                            "graph_snapshot" -> """{"ok":true,"data":{"maps":[{"id":358,"kind":"mindmap","title":"CON-253 Android","state":"open"},{"id":365,"kind":"flowchart","title":"CON-255 Plan","state":"open"}]}}"""
                            "chat_poll_events" -> """{"ok":true,"data":{"latest_seq":7,"events":[{"kind":"text_delta","text":"Hello from Rust!"}]}}"""
                            "hooks_list" -> """{"ok":true,"data":{"hooks":[{"name":"strict-tdd","event":"pre-message","scope":"project","enabled":true}]}}"""
                            "protocols_list" -> """{"ok":true,"data":{"protocols":[{"name":"plan-pipeline"}]}}"""
                            else -> """{"ok":true,"data":{}}"""
                        }
                        LinuxExecResult("2", resp, "", 0)
                    }
                    else -> LinuxExecResult("0", "", "", 0)
                }
            }
        }

        val client = RustBridgeClient(fakeLinux)
        val health = client.ensureBridgeRunning()
        assertTrue(health.isReady)
        assertEquals("0.1.31", health.version)
        assertTrue(health.daemonConnected)

        val adapters = client.authorizedModels().getOrThrow()
        assertEquals(1, adapters.size)
        assertEquals("agy", adapters[0].id)
        assertTrue(adapters[0].signedIn)
        assertEquals("v@gmail.com", adapters[0].accountSummary)
        assertEquals(2, adapters[0].models.size)

        val journal = client.journalBrowse().getOrThrow()
        assertEquals(1, journal.size)
        assertEquals(42, journal[0].id)
        assertTrue(journal[0].open)

        val graph = client.graphSnapshot().getOrThrow()
        assertEquals(1, graph.knowledgeNodes.size)
        assertEquals(1, graph.flowchartSteps.size)
        assertEquals("CON-255 Plan", graph.flowchartSteps[0].title)

        val poll = client.chatPollEvents(0).getOrThrow()
        assertEquals(7L, poll.latestSeq)
        assertEquals("Hello from Rust!", poll.events[0].optString("text"))

        val hooks = client.hooksList().getOrThrow()
        assertEquals("strict-tdd", hooks[0].name)

        val protos = client.protocolsList().getOrThrow()
        assertEquals(listOf("plan-pipeline"), protos)
    }
}
