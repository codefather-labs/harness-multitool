package dev.ultimatool.android.debug

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.HttpURLConnection
import java.net.URL

class DebugRouterTest {
    @Test
    fun refusesToStartWhenGatedOff() {
        val releaseRouter = DebugRouter(
            isDebugBuild = false,
            debugModeEnv = "1",
            bearerToken = "secret",
            statusProvider = { DebugStatusSnapshot("TERMINAL", "running", 2, false, 0) }
        )
        assertFalse(releaseRouter.start())

        val envOffRouter = DebugRouter(
            isDebugBuild = true,
            debugModeEnv = "0",
            bearerToken = "secret",
            statusProvider = { DebugStatusSnapshot("TERMINAL", "running", 2, false, 0) }
        )
        assertFalse(envOffRouter.start())
    }

    @Test
    fun enforcesBearerAuthStatusApproveAndAntiFlood() {
        var approved = 0
        val callbacks = mutableListOf<String>()
        val router = DebugRouter(
            isDebugBuild = true,
            debugModeEnv = "1",
            stepDebugEnv = "0",
            bearerToken = "test-token-123",
            maxRequestsPerSecond = 4,
            statusProvider = { DebugStatusSnapshot("TERMINAL_UNKERNEL", "running", 2, false, approved) },
            onApprove = { approved++ },
            callbackEmitter = { label, text ->
                callbacks.add(label)
                DebugCallbackClient.emit(label, text)
            }
        )

        assertTrue(router.start())
        try {
            assertEquals(listOf("e2e:debug-router-up"), callbacks)
            val base = "http://127.0.0.1:${router.port}"

            // 1. Missing bearer token -> 401
            val unauth = request("$base/debug/status", "GET", null)
            assertEquals(401, unauth.first)

            // 2. Valid bearer -> 200 status
            val status = request("$base/debug/status", "GET", "test-token-123")
            assertEquals(200, status.first)
            assertTrue(status.second.contains("TERMINAL_UNKERNEL"))

            // 3. Valid bearer -> 200 approve
            val approve = request("$base/debug/approve", "POST", "test-token-123")
            assertEquals(200, approve.first)
            assertEquals(1, approved)

            // 4. Anti-flood rate limit -> 429 on 5th request in <1s
            request("$base/debug/status", "GET", "test-token-123")
            val limited = request("$base/debug/status", "GET", "test-token-123")
            assertEquals(429, limited.first)
        } finally {
            router.stop()
        }
    }

    private fun request(url: String, method: String, token: String?): Pair<Int, String> {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = 3000
            readTimeout = 3000
            if (token != null) {
                setRequestProperty("Authorization", "Bearer $token")
            }
            if (method == "POST") {
                doOutput = true
                outputStream.use { it.write(ByteArray(0)) }
            }
        }
        val code = conn.responseCode
        val stream = if (code in 200..299) conn.inputStream else conn.errorStream
        val body = stream?.bufferedReader()?.use { it.readText() } ?: ""
        conn.disconnect()
        return code to body
    }
}
