package dev.ultimatool.android.daemon

import dev.ultimatool.android.agent.UiChatMessage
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

data class RemoteOpenResult(
    val ok: Boolean,
    val alreadyOpen: Boolean = false,
    val opened: Boolean = false,
    val error: String? = null
)

data class RemoteTranscriptResult(
    val ok: Boolean,
    val open: Boolean = false,
    val running: Boolean = false,
    val messages: List<UiChatMessage> = emptyList(),
    val error: String? = null
)

data class MobileCallbackEvent(
    val seq: Long,
    val kind: String,
    val session: String,
    val title: String,
    val body: String
)

data class MobileEventsPollResult(
    val ok: Boolean,
    val latestSeq: Long = 0L,
    val events: List<MobileCallbackEvent> = emptyList()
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

    /**
     * Fetches ALL conversations owned by a remote daemon (`all_conversations`: both open/live
     * sessions with `open = true` and closed/saved sessions with `open = false`), falling back
     * to `live_sessions` for older daemons.
     */
    suspend fun listAllConversations(target: DaemonTarget): Result<List<RemoteAgentSession>> = withContext(Dispatchers.IO) {
        runCatching {
            val reply = runCatching {
                conversationOpSync(target, JSONObject().put("op", "all_conversations"))
            }.getOrElse { err ->
                if (err.message?.contains("401") == true || err.message?.contains("403") == true) throw err
                conversationOpSync(target, JSONObject().put("op", "live_sessions"))
            }
            val arr = reply.optJSONArray("sessions") ?: return@runCatching emptyList()
            val out = mutableListOf<RemoteAgentSession>()
            for (i in 0 until arr.length()) {
                val s = arr.optJSONObject(i) ?: continue
                val id = s.optString("id", "").ifBlank { continue }
                val nick = s.optString("nick", "").ifBlank { null }
                val title = s.optString("title", "").ifBlank { nick ?: id.take(12) }
                val folder = s.optString("root", "").ifBlank { s.optString("folder", "") }.ifBlank { null }
                out.add(
                    RemoteAgentSession(
                        id = id,
                        nick = nick,
                        title = title,
                        adapter = s.optString("adapter", "").ifBlank { null },
                        model = s.optString("model", "").ifBlank { null },
                        folder = folder,
                        running = s.optBoolean("running", false),
                        open = if (s.has("open")) s.optBoolean("open", true) else true,
                        project = s.optString("project", "").ifBlank { null }
                    )
                )
            }
            out
        }
    }

    suspend fun listLiveSessions(target: DaemonTarget): Result<List<RemoteAgentSession>> = listAllConversations(target)

    suspend fun openRemoteConversation(
        target: DaemonTarget,
        sessionId: String,
        root: String? = null
    ): RemoteOpenResult = withContext(Dispatchers.IO) {
        runCatching {
            val payload = JSONObject()
                .put("op", "open_remote")
                .put("session", sessionId)
            if (!root.isNullOrBlank()) payload.put("root", root)
            val reply = conversationOpSync(target, payload)
            RemoteOpenResult(
                ok = reply.optBoolean("ok", true),
                alreadyOpen = reply.optBoolean("already_open", false),
                opened = reply.optBoolean("opened", false)
            )
        }.getOrElse { err ->
            RemoteOpenResult(ok = false, error = err.message ?: err::class.java.simpleName)
        }
    }

    suspend fun fetchSessionTranscript(
        target: DaemonTarget,
        sessionId: String,
        root: String? = null,
        limit: Int = 80
    ): RemoteTranscriptResult = withContext(Dispatchers.IO) {
        runCatching {
            val payload = JSONObject()
                .put("op", "session_transcript")
                .put("session", sessionId)
                .put("limit", limit)
            if (!root.isNullOrBlank()) payload.put("root", root)
            val reply = conversationOpSync(target, payload)
            val arr = reply.optJSONArray("messages")
            val msgs = mutableListOf<UiChatMessage>()
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val m = arr.optJSONObject(i) ?: continue
                    val role = m.optString("role", "assistant")
                    val content = m.optString("content", "")
                    if (content.isBlank()) continue
                    msgs.add(
                        UiChatMessage(
                            id = "remote-$sessionId-$i-${content.hashCode()}",
                            role = role,
                            content = content,
                            toolName = m.optString("toolName", "").ifBlank { null },
                            isError = m.optBoolean("isError", false),
                            timestampMs = m.optLong("timestampMs", 0L)
                        )
                    )
                }
            }
            RemoteTranscriptResult(
                ok = reply.optBoolean("ok", true),
                open = reply.optBoolean("open", false),
                running = reply.optBoolean("running", false),
                messages = msgs
            )
        }.getOrElse { err ->
            RemoteTranscriptResult(ok = false, error = err.message ?: err::class.java.simpleName)
        }
    }

    suspend fun registerMobileClient(target: DaemonTarget, clientId: String): Boolean = withContext(Dispatchers.IO) {
        runCatching {
            val reply = conversationOpSync(
                target,
                JSONObject().put("op", "mobile_register").put("client_id", clientId)
            )
            reply.optBoolean("ok", true)
        }.getOrDefault(false)
    }

    suspend fun pollMobileEvents(
        target: DaemonTarget,
        clientId: String,
        afterSeq: Long
    ): MobileEventsPollResult = withContext(Dispatchers.IO) {
        runCatching {
            val reply = conversationOpSync(
                target,
                JSONObject()
                    .put("op", "mobile_events")
                    .put("client_id", clientId)
                    .put("after_seq", afterSeq)
            )
            val latest = reply.optLong("latest_seq", afterSeq)
            val arr = reply.optJSONArray("events")
            val list = mutableListOf<MobileCallbackEvent>()
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val e = arr.optJSONObject(i) ?: continue
                    list.add(
                        MobileCallbackEvent(
                            seq = e.optLong("seq", 0L),
                            kind = e.optString("kind", "callback"),
                            session = e.optString("session", ""),
                            title = e.optString("title", "Ultimatool"),
                            body = e.optString("body", "")
                        )
                    )
                }
            }
            MobileEventsPollResult(ok = true, latestSeq = latest, events = list)
        }.getOrDefault(MobileEventsPollResult(ok = false, latestSeq = afterSeq))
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
            setRequestProperty("ngrok-skip-browser-warning", "true")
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
