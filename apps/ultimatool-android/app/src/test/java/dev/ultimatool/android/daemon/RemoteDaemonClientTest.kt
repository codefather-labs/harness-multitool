package dev.ultimatool.android.daemon

import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.test.runTest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetSocketAddress

class RemoteDaemonClientTest {
    @Test
    fun healthAllConversationsTranscriptOpenRemoteMobileEventsAndAuthWork() = runTest {
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        val receivedDeliveries = mutableListOf<String>()
        val openedSessions = mutableListOf<String>()

        server.createContext("/health") { ex ->
            val resp = JSONObject().put("ok", true).put("build", "0.1.31-test").toString().toByteArray()
            ex.sendResponseHeaders(200, resp.size.toLong())
            ex.responseBody.use { it.write(resp) }
        }
        server.createContext("/conversations") { ex ->
            val auth = ex.requestHeaders.getFirst("Authorization")
            if (auth != "Bearer secret-token") {
                val err = JSONObject().put("error", "bad token").toString().toByteArray()
                ex.sendResponseHeaders(401, err.size.toLong())
                ex.responseBody.use { it.write(err) }
                return@createContext
            }
            val req = JSONObject(ex.requestBody.bufferedReader().readText())
            val respObj = when (req.optString("op")) {
                "all_conversations" -> JSONObject().put(
                    "sessions", JSONArray()
                        .put(
                            JSONObject()
                                .put("id", "sess-open")
                                .put("nick", "multitool-arch")
                                .put("adapter", "agy")
                                .put("model", "gemini-4-neon-medium")
                                .put("open", true)
                                .put("running", true)
                        )
                        .put(
                            JSONObject()
                                .put("id", "sess-closed")
                                .put("title", "Old Windows Task")
                                .put("root", "C:\\proj")
                                .put("open", false)
                                .put("running", false)
                        )
                )
                "session_transcript" -> JSONObject()
                    .put("ok", true)
                    .put("open", req.optString("session") == "sess-open")
                    .put("running", false)
                    .put(
                        "messages", JSONArray()
                            .put(JSONObject().put("role", "user").put("content", "build it"))
                            .put(JSONObject().put("role", "assistant").put("content", "done"))
                    )
                "open_remote" -> {
                    openedSessions.add(req.getString("session"))
                    JSONObject().put("ok", true).put("opened", true)
                }
                "mobile_events" -> JSONObject()
                    .put("ok", true)
                    .put("latest_seq", 7)
                    .put(
                        "events", JSONArray().put(
                            JSONObject()
                                .put("seq", 7)
                                .put("kind", "pipeline:plan")
                                .put("session", "sess-open")
                                .put("title", "Plan Done")
                                .put("body", "All 4 tasks verified")
                        )
                    )
                "deliver_user" -> {
                    receivedDeliveries.add("${req.getString("session")}:${req.getString("text")}")
                    JSONObject().put("delivered", true)
                }
                else -> JSONObject().put("ok", true)
            }
            val resp = respObj.toString().toByteArray()
            ex.sendResponseHeaders(200, resp.size.toLong())
            ex.responseBody.use { it.write(resp) }
        }
        server.start()

        try {
            val port = server.address.port
            val client = RemoteDaemonClient()
            val goodTarget = DaemonTarget("r1", "Work PC", "http://127.0.0.1:$port", "secret-token")

            val health = client.checkHealth(goodTarget)
            assertTrue(health.ok)
            assertEquals("0.1.31-test", health.build)

            val sessions = client.listAllConversations(goodTarget).getOrThrow()
            assertEquals(2, sessions.size)
            assertTrue(sessions[0].open)
            assertFalse(sessions[1].open)

            val tx = client.fetchSessionTranscript(goodTarget, "sess-closed")
            assertTrue(tx.ok)
            assertFalse(tx.open)
            assertEquals(2, tx.messages.size)

            val openRes = client.openRemoteConversation(goodTarget, "sess-closed", "C:\\proj")
            assertTrue(openRes.ok && openRes.opened)
            assertEquals(listOf("sess-closed"), openedSessions)

            val events = client.pollMobileEvents(goodTarget, "android-1", 0L)
            assertTrue(events.ok)
            assertEquals(7L, events.latestSeq)
            assertEquals("Plan Done", events.events.single().title)

            val delivery = client.deliverUserMessage(goodTarget, "sess-open", "hello from android")
            assertTrue(delivery.ok && delivery.delivered)
            assertEquals(listOf("sess-open:hello from android"), receivedDeliveries)

            val badTarget = goodTarget.copy(bearerToken = "wrong-token")
            val unauthorized = client.listAllConversations(badTarget)
            assertTrue(unauthorized.isFailure)
            assertTrue(unauthorized.exceptionOrNull()?.message?.contains("401") == true)
        } finally {
            server.stop(0)
        }
    }
}
