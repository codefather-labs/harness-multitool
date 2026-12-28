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
                        val reqJson = extractRpcPayload(command)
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
        assertEquals(listOf("plan-pipeline"), protos.map { it.name })
    }

    @Test
    fun unwrapsDesktopBridgeSeqEventEnvelopesAndReducesFullStream() = runTest {
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                val reqJson = extractRpcPayload(command)
                val op = org.json.JSONObject(reqJson).optString("op")
                val resp = when (op) {
                    "chat_poll_events" -> """{
                        "ok":true,
                        "data":{
                            "last_seq":14,
                            "events":[
                                {"seq":10,"event":{"kind":"turn_started","tab":2,"provider":"agy","model":"gemini-4-neon-medium"}},
                                {"seq":11,"event":{"kind":"thinking","tab":2,"text":"Checking workspace..."}},
                                {"seq":12,"event":{"kind":"tool_call","tab":2,"id":"call-1","name":"run_command","summary":"ls -la","input":"{\"cmd\":\"ls -la\"}","map_tab":"flowcharts","map_id":366}},
                                {"seq":13,"event":{"kind":"tool_decision","tab":2,"id":"call-1","allowed":true,"by":"policy"}},
                                {"seq":14,"event":{"kind":"tool_result","tab":2,"id":"call-1","is_error":false,"output":"total 42"}}
                            ]
                        }
                    }"""
                    "project_map_preview" -> """{
                        "ok":true,
                        "data":{
                            "id":366,
                            "kind":"flowchart",
                            "title":"Plan #366",
                            "root":2589,
                            "state":"open",
                            "nodes":[
                                {"id":2590,"kind":"start","text":"Start","state":"done"},
                                {"id":2591,"kind":"process","text":"Fix bridge","state":"open","active":true}
                            ]
                        }
                    }"""
                    "project_session_messages" -> """{
                        "ok":true,
                        "data":{
                            "messages":[
                                {"id":"u-1","role":"user","content":"привет"},
                                {"id":"t-1","call_id":"call-1","role":"tool","label":"run_command","content":"ls -la","input":"{}","output":"ok","status":"done","decided_by":"policy","map_tab":"flowcharts","map_id":366},
                                {"id":"h-1","role":"hook","label":"strict-tdd","point":"Stop","outcome":"reminder","content":"Run tests"},
                                {"id":"cb-1","role":"callback","kind":"pipeline","label":"pipeline:plan","content":"Task 1"},
                                {"id":"a-1","role":"assistant","content":"Привет! Всё работает.","thinking":"Thought briefly"}
                            ]
                        }
                    }"""
                    else -> """{"ok":true,"data":{}}"""
                }
                return LinuxExecResult("1", resp, "", 0)
            }
        }

        val client = RustBridgeClient(fakeLinux)
        val poll = client.chatPollEvents(9).getOrThrow()
        assertEquals(14L, poll.latestSeq)
        assertEquals(5, poll.events.size)
        assertEquals("turn_started", poll.events[0].optString("kind"))

        val reducer = RustChatEventProcessor(tabId = 2L)
        for (ev in poll.events) {
            assertTrue(reducer.apply(ev))
        }
        // Apply text + hook + inbound + turn_finished
        reducer.apply(org.json.JSONObject("""{"kind":"hook","tab":2,"hook":"docs-mirror","point":"Stop","outcome":"reminder","text":"All synced"}"""))
        reducer.apply(org.json.JSONObject("""{"kind":"inbound","tab":2,"inbound_kind":"monitor","label":"monitor:ci","text":"CI green"}"""))
        reducer.apply(org.json.JSONObject("""{"kind":"text","tab":2,"text":"Привет! Всё работает."}"""))
        reducer.apply(org.json.JSONObject("""{"kind":"turn_finished","tab":2,"usage":{"input_tokens":120,"output_tokens":45},"cost_micro_usd":1500}"""))

        assertTrue(reducer.finished)
        assertEquals(366L, reducer.activeMapId)
        val msgs = reducer.messages()
        val toolMsg = msgs.first { it.role == "tool" }
        assertEquals("run_command", toolMsg.toolName)
        assertEquals("done", toolMsg.toolStatus)
        assertEquals("policy", toolMsg.decidedBy)
        assertEquals("total 42", toolMsg.toolOutput)
        assertEquals(366L, toolMsg.mapId)

        val hookMsg = msgs.first { it.role == "hook" }
        assertEquals("docs-mirror", hookMsg.meta)
        assertEquals("Stop", hookMsg.hookPoint)

        val cbMsg = msgs.first { it.role == "callback" }
        assertEquals("monitor", cbMsg.inboundKind)
        assertEquals("CI green", cbMsg.content)

        val assistantMsg = msgs.last { it.role == "assistant" }
        assertEquals("Привет! Всё работает.", assistantMsg.content)
        assertEquals("120in / 45out tok · $0.0015", assistantMsg.usageSummary)

        val preview = client.projectMapPreview(366L).getOrThrow()
        assertEquals("flowchart", preview.kind)
        assertEquals(2, preview.nodes.size)

        val sessionMsgs = client.projectSessionMessages("s-1").getOrThrow()
        assertEquals(5, sessionMsgs.size)
        assertEquals("tool", sessionMsgs[1].role)
        assertEquals("hook", sessionMsgs[2].role)
        assertEquals("callback", sessionMsgs[3].role)
    }

    @Test
    fun chatPollEventsSendsWaitMsDirectCurlAndStreamsThinkingThenTextIncrementally() = runTest {
        var capturedCmd = ""
        val fakeLinux = object : LinuxCommandExecutor {
            override suspend fun exec(command: String, timeoutMs: Long): LinuxExecResult {
                capturedCmd = command
                return LinuxExecResult(
                    "1",
                    """{"ok":true,"data":{"last_seq":3,"events":[
                        {"seq":1,"event":{"kind":"thinking","tab":1,"text":"Part A "}},
                        {"seq":2,"event":{"kind":"thinking","tab":1,"text":"Part B"}},
                        {"seq":3,"event":{"kind":"text","tab":1,"text":"Hello "}}
                    ]}}""",
                    "",
                    0
                )
            }
        }

        val client = RustBridgeClient(fakeLinux)
        val poll = client.chatPollEvents(afterSeq = 99L, waitMs = 350L).getOrThrow()
        assertTrue("uses single-process curl without base64", !capturedCmd.contains("base64"))
        val payload = org.json.JSONObject(extractRpcPayload(capturedCmd))
        assertEquals(350L, payload.getJSONObject("args").getLong("wait_ms"))
        // Server reset recovery: afterSeq=99 -> last_seq=3 adopted when events arrive
        assertEquals(3L, poll.latestSeq)

        val reducer = RustChatEventProcessor(tabId = 1L)
        for (ev in poll.events) {
            assertTrue(reducer.apply(ev))
        }
        assertEquals("Typing…", reducer.statusText)
        assertEquals("Part A Part B", reducer.messages().last().thinking)
        assertEquals("Hello ", reducer.messages().last().content)

        reducer.apply(org.json.JSONObject("""{"kind":"text","tab":1,"text":"world!"}"""))
        assertEquals("Hello world!", reducer.messages().last().content)
        reducer.apply(org.json.JSONObject("""{"kind":"turn_finished","tab":1}"""))
        assertTrue(reducer.finished)
    }

    private fun extractRpcPayload(command: String): String {
        val b64 = Regex("printf %s '([^']+)'").find(command)?.groupValues?.get(1)
        if (!b64.isNullOrBlank()) {
            return String(java.util.Base64.getDecoder().decode(b64), Charsets.UTF_8)
        }
        return Regex("-d '([^']+)'").find(command)?.groupValues?.get(1).orEmpty()
    }
}
