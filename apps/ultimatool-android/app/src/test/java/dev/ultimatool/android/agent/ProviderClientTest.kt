package dev.ultimatool.android.agent

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ProviderClientTest {
    @Test
    fun ollamaRequestAndResponseParseToolCallsAndThinking() {
        val req = HttpProviderClient.buildOllamaRequestBody(
            model = "qwen2.5-coder:14b",
            systemPrompt = "sys",
            messages = listOf(LlmMessage(role = "user", content = "check kernel")),
            tools = LinuxToolExecutor.defaultToolSpecs()
        )
        assertEquals("qwen2.5-coder:14b", req.getString("model"))
        assertTrue(req.getJSONArray("tools").length() == 6)

        val raw = """
            {
              "message": {
                "role": "assistant",
                "thinking": "Need to run uname",
                "content": "",
                "tool_calls": [
                  { "id": "call-1", "function": { "name": "shell", "arguments": { "command": "uname -a" } } }
                ]
              }
            }
        """.trimIndent()
        val parsed = HttpProviderClient.parseOllamaResponse(raw)
        assertEquals("Need to run uname", parsed.thinking)
        assertEquals(1, parsed.toolCalls.size)
        assertEquals("shell", parsed.toolCalls[0].name)
        assertEquals("uname -a", parsed.toolCalls[0].arguments.getString("command"))
    }

    @Test
    fun openAiAndAnthropicAndGeminiResponsesParseToolCalls() {
        val openAiRaw = """
            {"choices":[{"message":{"content":"","tool_calls":[{"id":"o1","function":{"name":"list_dir","arguments":"{\"path\":\"/workspace\"}"}}]}}]}
        """.trimIndent()
        val o = HttpProviderClient.parseOpenAiResponse(openAiRaw)
        assertEquals("list_dir", o.toolCalls.single().name)
        assertEquals("/workspace", o.toolCalls.single().arguments.getString("path"))

        val anthropicRaw = """
            {"content":[{"type":"text","text":"Checking."},{"type":"tool_use","id":"a1","name":"read_file","input":{"path":"/etc/os-release"}}]}
        """.trimIndent()
        val a = HttpProviderClient.parseAnthropicResponse(anthropicRaw)
        assertEquals("Checking.", a.content)
        assertEquals("read_file", a.toolCalls.single().name)

        val geminiRaw = """
            {"candidates":[{"content":{"parts":[{"functionCall":{"name":"shell","args":{"command":"ls"}}}]}}]}
        """.trimIndent()
        val g = HttpProviderClient.parseGeminiResponse(geminiRaw)
        assertEquals("shell", g.toolCalls.single().name)
        assertEquals("ls", g.toolCalls.single().arguments.getString("command"))
    }
}
