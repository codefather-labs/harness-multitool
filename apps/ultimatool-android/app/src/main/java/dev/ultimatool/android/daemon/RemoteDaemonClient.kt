package dev.ultimatool.android.daemon

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL

data class DaemonHealthResult(
    val ok: Boolean,
    val build: String? = null,
    val error: String? = null
)

data class RemoteDeliveryResult(
    val ok: Boolean,
    val delivered: Boolean = false,
    val error: String? = null
)

class RemoteDaemonClient {
    suspend fun checkHealth(target: DaemonTarget): DaemonHealthResult = withContext(Dispatchers.IO) {
        if (target.baseUrl.isBlank()) {
            return@withContext DaemonHealthResult(ok = false, error = "Empty daemon URL")
        }
        runCatching {
            val (code, body) = request("GET", "${target.baseUrl}/health", target.bearerToken, null)
            if (code !in 200..299) {
                return@runCatching DaemonHealthResult(ok = false, error = "HTTP $code: ${body.take(160)}")
            }
            val obj = JSONObject(body)
            DaemonHealthResult(
                ok = obj.optBoolean("ok", true),
                build = obj.optString("build", "").ifBlank { null }
            )
        }.getOrElse { err ->
            DaemonHealthResult(ok = false, error = err.message ?: err::class.java.simpleName)
        }
    }

    suspend fun listLiveSessions(target: DaemonTarget): Result<List<RemoteAgentSession>> = withContext(Dispatchers.IO) {
        runCatching {
            val reply = conversationOpSync(target, JSONObject().put("op", "live_sessions"))
            val arr = reply.optJSONArray("sessions") ?: return@runCatching emptyList()
            val out = mutableListOf<RemoteAgentSession>()
            for (i in 0 until arr.length()) {
                val s = arr.optJSONObject(i) ?: continue
                val id = s.optString("id", "").ifBlank { continue }
                val nick = s.optString("nick", "").ifBlank { null }
                val title = s.optString("title", "").ifBlank { nick ?: id.take(12) }
                out.add(
                    RemoteAgentSession(
                        id = id,
                        nick = nick,
                        title = title,
                        adapter = s.optString("adapter", "").ifBlank { null },
                        model = s.optString("model", "").ifBlank { null },
                        folder = s.optString("folder", "").ifBlank { null },
                        running = s.optBoolean("running", false)
                    )
                )
            }
            out
        }
    }

    suspend fun deliverUserMessage(
        target: DaemonTarget,
        sessionId: String,
        text: String
    ): RemoteDeliveryResult = withContext(Dispatchers.IO) {
        runCatching {
            val payload = JSONObject()
                .put("op", "deliver_user")
                .put("session", sessionId)
                .put("label", "ultimatool-android")
                .put("text", text)
            val reply = conversationOpSync(target, payload)
            RemoteDeliveryResult(
                ok = true,
                delivered = reply.optBoolean("delivered", true)
            )
        }.getOrElse { err ->
            RemoteDeliveryResult(ok = false, error = err.message ?: err::class.java.simpleName)
        }
    }

    suspend fun conversationOp(target: DaemonTarget, payload: JSONObject): Result<JSONObject> =
        withContext(Dispatchers.IO) {
            runCatching { conversationOpSync(target, payload) }
        }

    private fun conversationOpSync(target: DaemonTarget, payload: JSONObject): JSONObject {
        val (code, body) = request(
            method = "POST",
            urlStr = "${target.baseUrl}/conversations",
            bearerToken = target.bearerToken,
            jsonBody = payload.toString()
        )
        if (code == 401 || code == 403) {
            throw IllegalStateException("Unauthorized (HTTP $code): check daemon bearer token")
        }
        if (code !in 200..299) {
            throw IllegalStateException("Daemon HTTP $code: ${body.take(240)}")
        }
        return if (body.isBlank()) JSONObject() else JSONObject(body)
    }

    private fun request(
        method: String,
        urlStr: String,
        bearerToken: String,
        jsonBody: String?
    ): Pair<Int, String> {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = 8_000
            readTimeout = 20_000
            setRequestProperty("Accept", "application/json")
            if (bearerToken.isNotBlank()) {
                setRequestProperty("Authorization", "Bearer ${bearerToken.trim()}")
            }
            if (jsonBody != null) {
                setRequestProperty("Content-Type", "application/json")
                doOutput = true
            }
        }
        return try {
            if (jsonBody != null) {
                conn.outputStream.use { it.write(jsonBody.toByteArray(Charsets.UTF_8)) }
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val text = stream?.use {
                BufferedReader(InputStreamReader(it, Charsets.UTF_8)).readText()
            }.orEmpty()
            code to text
        } finally {
            conn.disconnect()
        }
    }
}
