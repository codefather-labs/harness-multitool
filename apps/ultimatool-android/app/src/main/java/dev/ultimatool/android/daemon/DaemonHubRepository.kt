package dev.ultimatool.android.daemon

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

data class RemoteAgentSession(
    val id: String,
    val nick: String?,
    val title: String,
    val adapter: String?,
    val model: String?,
    val folder: String?,
    val running: Boolean,
    val open: Boolean = true,
    val project: String? = null
)

data class DaemonTarget(
    val id: String,
    val name: String,
    val baseUrl: String,
    val bearerToken: String,
    val isLocal: Boolean = false,
    val connected: Boolean = isLocal,
    val build: String? = null,
    val lastError: String? = null,
    val agents: List<RemoteAgentSession> = emptyList()
)

class DaemonHubRepository(
    private val storageFile: File? = null
) {
    companion object {
        const val LOCAL_DAEMON_ID = "local"

        fun localTarget(): DaemonTarget = DaemonTarget(
            id = LOCAL_DAEMON_ID,
            name = "Local Linux (This Device)",
            baseUrl = "local://unkernel",
            bearerToken = "",
            isLocal = true,
            connected = true,
            build = "embedded-linux-7.3"
        )
    }

    private val _daemons = MutableStateFlow<List<DaemonTarget>>(loadInitial())
    val daemons: StateFlow<List<DaemonTarget>> = _daemons.asStateFlow()

    private val _activeDaemonId = MutableStateFlow(LOCAL_DAEMON_ID)
    val activeDaemonId: StateFlow<String> = _activeDaemonId.asStateFlow()

    fun activeDaemon(): DaemonTarget =
        _daemons.value.firstOrNull { it.id == _activeDaemonId.value } ?: localTarget()

    fun selectDaemon(id: String) {
        if (_daemons.value.any { it.id == id }) {
            _activeDaemonId.value = id
        }
    }

    fun addRemoteDaemon(name: String, baseUrl: String, bearerToken: String): DaemonTarget {
        val normalizedUrl = normalizeBaseUrl(baseUrl)
        val entry = DaemonTarget(
            id = "remote-${UUID.randomUUID().toString().take(8)}",
            name = name.trim().ifBlank { normalizedUrl },
            baseUrl = normalizedUrl,
            bearerToken = bearerToken.trim(),
            isLocal = false,
            connected = false
        )
        _daemons.value = _daemons.value + entry
        persist()
        return entry
    }

    fun updateRemoteStatus(
        id: String,
        connected: Boolean,
        build: String? = null,
        agents: List<RemoteAgentSession>? = null,
        error: String? = null
    ) {
        _daemons.value = _daemons.value.map { d ->
            if (d.id != id) d
            else d.copy(
                connected = connected,
                build = build ?: d.build,
                agents = agents ?: d.agents,
                lastError = error
            )
        }
    }

    fun removeRemoteDaemon(id: String) {
        if (id == LOCAL_DAEMON_ID) return
        _daemons.value = _daemons.value.filterNot { it.id == id }
        if (_activeDaemonId.value == id) {
            _activeDaemonId.value = LOCAL_DAEMON_ID
        }
        persist()
    }

    private fun loadInitial(): List<DaemonTarget> {
        val base = mutableListOf(localTarget())
        val file = storageFile ?: return base
        if (!file.isFile) return base
        runCatching {
            val arr = JSONArray(file.readText(Charsets.UTF_8))
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                val id = obj.optString("id", "").ifBlank { continue }
                if (id == LOCAL_DAEMON_ID) continue
                base.add(
                    DaemonTarget(
                        id = id,
                        name = obj.optString("name", "Remote PC"),
                        baseUrl = normalizeBaseUrl(obj.optString("baseUrl", "")),
                        bearerToken = obj.optString("bearerToken", ""),
                        isLocal = false,
                        connected = false
                    )
                )
            }
        }
        return base
    }

    private fun persist() {
        val file = storageFile ?: return
        runCatching {
            file.parentFile?.mkdirs()
            val arr = JSONArray()
            for (d in _daemons.value) {
                if (d.isLocal) continue
                arr.put(
                    JSONObject()
                        .put("id", d.id)
                        .put("name", d.name)
                        .put("baseUrl", d.baseUrl)
                        .put("bearerToken", d.bearerToken)
                )
            }
            file.writeText(arr.toString(), Charsets.UTF_8)
        }
    }

    private fun normalizeBaseUrl(raw: String): String {
        val trimmed = raw.trim().trimEnd('/')
        if (trimmed.isEmpty()) return ""
        return if (trimmed.contains("://")) trimmed else "http://$trimmed"
    }
}
