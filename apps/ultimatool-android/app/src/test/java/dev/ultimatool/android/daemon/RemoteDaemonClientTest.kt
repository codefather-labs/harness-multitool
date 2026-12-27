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
    fun healthLiveSessionsDeliverUserAndAuthRejectionWorkAgainstHttpDaemon() = runTest {
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        val receivedDeliveries = mutableListOf<String>()

        server.createContext("/health") { ex ->
            val resp = JSONObject().put("ok", true).put("build", "0.1.30-test").toString().toByteArray()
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
                "live_sessions" -> JSONObject().put(
                    "sessions", JSONArray().put(
                        JSONObject()
                            .put("id", "sess-pc1")
                            .put("nick", "multitool-arch")
                            .put("adapter", "agy")
                            .put("model", "gemini-4-neon-medium")
                            .put("running", true)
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
            assertEquals("0.1.30-test", health.build)

            val sessions = client.listLiveSessions(goodTarget).getOrThrow()
            assertEquals(1, sessions.size)
            assertEquals("multitool-arch", sessions[0].nick)
            assertTrue(sessions[0].running)

            val delivery = client.deliverUserMessage(goodTarget, "sess-pc1", "hello from android")
            assertTrue(delivery.ok)
            assertTrue(delivery.delivered)
            assertEquals(listOf("sess-pc1:hello from android"), receivedDeliveries)

            val badTarget = goodTarget.copy(bearerToken = "wrong-token")
            val unauthorized = client.listLiveSessions(badTarget)
            assertTrue(unauthorized.isFailure)
            assertTrue(unauthorized.exceptionOrNull()?.message?.contains("401") == true)
        } finally {
            server.stop(0)
        }
    }
}
