package dev.ultimatool.android.harness

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class LocalJournalEntry(
    val id: Int,
    val scopeId: String = LocalJournalStore.DEFAULT_SCOPE,
    val category: String,
    val body: String,
    val flags: List<String> = emptyList(),
    val tags: List<String> = emptyList(),
    val open: Boolean = true,
    val resolution: String? = null,
    val createdAtMs: Long = System.currentTimeMillis()
)

data class KnowledgeNode(
    val id: Int,
    val scopeId: String = LocalJournalStore.DEFAULT_SCOPE,
    val kind: String,
    val title: String,
    val detail: String = "",
    val createdAtMs: Long = System.currentTimeMillis()
)

data class FlowchartStep(
    val id: Int,
    val scopeId: String = LocalJournalStore.DEFAULT_SCOPE,
    val title: String,
    val status: String = "open", // open | done | dropped
    val createdAtMs: Long = System.currentTimeMillis()
)

/**
 * On-device persisted per-project / per-conversation Harness Workspace store
 * (`context.filesDir/journal.json`) holding scoped Journal entries, Knowledge Graph nodes,
 * and Flowchart steps — works offline and alongside remote daemons.
 */
class LocalJournalStore(
    private val file: File? = null
) {
    private val _entries = MutableStateFlow<List<LocalJournalEntry>>(emptyList())
    val entries: StateFlow<List<LocalJournalEntry>> = _entries.asStateFlow()

    private val _knowledgeNodes = MutableStateFlow<List<KnowledgeNode>>(emptyList())
    val knowledgeNodes: StateFlow<List<KnowledgeNode>> = _knowledgeNodes.asStateFlow()

    private val _flowchartSteps = MutableStateFlow<List<FlowchartStep>>(emptyList())
    val flowchartSteps: StateFlow<List<FlowchartStep>> = _flowchartSteps.asStateFlow()

    init {
        loadAll()
    }

    fun entriesForScope(scopeId: String): List<LocalJournalEntry> =
        _entries.value.filter { it.scopeId == scopeId }

    fun knowledgeNodesForScope(scopeId: String): List<KnowledgeNode> =
        _knowledgeNodes.value.filter { it.scopeId == scopeId }

    fun flowchartStepsForScope(scopeId: String): List<FlowchartStep> =
        _flowchartSteps.value.filter { it.scopeId == scopeId }

    fun add(
        category: String,
        body: String,
        flags: List<String> = emptyList(),
        tags: List<String> = emptyList(),
        scopeId: String = DEFAULT_SCOPE
    ): LocalJournalEntry {
        val nextId = (_entries.value.maxOfOrNull { it.id } ?: 0) + 1
        val entry = LocalJournalEntry(
            id = nextId,
            scopeId = scopeId.ifBlank { DEFAULT_SCOPE },
            category = category.trim().ifBlank { "note" },
            body = body.trim(),
            flags = flags,
            tags = tags,
            open = flags.any { it == "todo" || it == "question" || it == "problem" }
        )
        _entries.value = listOf(entry) + _entries.value
        saveAll()
        return entry
    }

    fun close(id: Int, resolution: String) {
        _entries.value = _entries.value.map { e ->
            if (e.id != id) e else e.copy(open = false, resolution = resolution.trim())
        }
        saveAll()
    }

    fun search(query: String, scopeId: String? = null): List<LocalJournalEntry> {
        val base = if (scopeId == null) _entries.value else entriesForScope(scopeId)
        val q = query.trim().lowercase()
        if (q.isEmpty()) return base
        return base.filter { e ->
            e.body.lowercase().contains(q) ||
                e.category.lowercase().contains(q) ||
                e.tags.any { it.lowercase().contains(q) } ||
                e.flags.any { it.lowercase().contains(q) }
        }
    }

    fun addKnowledgeNode(
        scopeId: String,
        kind: String,
        title: String,
        detail: String = ""
    ): KnowledgeNode {
        val nextId = (_knowledgeNodes.value.maxOfOrNull { it.id } ?: 0) + 1
        val node = KnowledgeNode(
            id = nextId,
            scopeId = scopeId.ifBlank { DEFAULT_SCOPE },
            kind = kind.trim().ifBlank { "fact" },
            title = title.trim(),
            detail = detail.trim()
        )
        _knowledgeNodes.value = listOf(node) + _knowledgeNodes.value
        saveAll()
        return node
    }

    fun addFlowchartStep(
        scopeId: String,
        title: String
    ): FlowchartStep {
        val nextId = (_flowchartSteps.value.maxOfOrNull { it.id } ?: 0) + 1
        val step = FlowchartStep(
            id = nextId,
            scopeId = scopeId.ifBlank { DEFAULT_SCOPE },
            title = title.trim(),
            status = "open"
        )
        _flowchartSteps.value = _flowchartSteps.value + step
        saveAll()
        return step
    }

    fun setFlowchartStepStatus(id: Int, status: String) {
        val normalized = when (status) {
            "done", "dropped" -> status
            else -> "open"
        }
        _flowchartSteps.value = _flowchartSteps.value.map { s ->
            if (s.id != id) s else s.copy(status = normalized)
        }
        saveAll()
    }

    private fun loadAll() {
        val f = file ?: return
        if (!f.isFile) return
        runCatching {
            val raw = f.readText(Charsets.UTF_8).trim()
            if (raw.startsWith("[")) {
                // Backward-compatible legacy JSONArray of journal entries
                _entries.value = parseEntries(JSONArray(raw))
                _knowledgeNodes.value = emptyList()
                _flowchartSteps.value = emptyList()
            } else if (raw.startsWith("{")) {
                val obj = JSONObject(raw)
                _entries.value = parseEntries(obj.optJSONArray("entries"))
                _knowledgeNodes.value = parseKnowledgeNodes(obj.optJSONArray("knowledgeNodes"))
                _flowchartSteps.value = parseFlowchartSteps(obj.optJSONArray("flowchartSteps"))
            }
        }
    }

    private fun saveAll() {
        val f = file ?: return
        runCatching {
            f.parentFile?.mkdirs()
            val entriesArr = JSONArray()
            for (e in _entries.value) {
                entriesArr.put(
                    JSONObject()
                        .put("id", e.id)
                        .put("scopeId", e.scopeId)
                        .put("category", e.category)
                        .put("body", e.body)
                        .put("flags", JSONArray(e.flags))
                        .put("tags", JSONArray(e.tags))
                        .put("open", e.open)
                        .put("resolution", e.resolution ?: "")
                        .put("createdAtMs", e.createdAtMs)
                )
            }
            val nodesArr = JSONArray()
            for (n in _knowledgeNodes.value) {
                nodesArr.put(
                    JSONObject()
                        .put("id", n.id)
                        .put("scopeId", n.scopeId)
                        .put("kind", n.kind)
                        .put("title", n.title)
                        .put("detail", n.detail)
                        .put("createdAtMs", n.createdAtMs)
                )
            }
            val stepsArr = JSONArray()
            for (s in _flowchartSteps.value) {
                stepsArr.put(
                    JSONObject()
                        .put("id", s.id)
                        .put("scopeId", s.scopeId)
                        .put("title", s.title)
                        .put("status", s.status)
                        .put("createdAtMs", s.createdAtMs)
                )
            }
            val root = JSONObject()
                .put("entries", entriesArr)
                .put("knowledgeNodes", nodesArr)
                .put("flowchartSteps", stepsArr)
            f.writeText(root.toString(), Charsets.UTF_8)
        }
    }

    private fun parseEntries(arr: JSONArray?): List<LocalJournalEntry> {
        if (arr == null) return emptyList()
        return buildList {
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                add(
                    LocalJournalEntry(
                        id = o.optInt("id", i + 1),
                        scopeId = o.optString("scopeId", DEFAULT_SCOPE).ifBlank { DEFAULT_SCOPE },
                        category = o.optString("category", "note"),
                        body = o.optString("body", ""),
                        flags = jsonArrayToList(o.optJSONArray("flags")),
                        tags = jsonArrayToList(o.optJSONArray("tags")),
                        open = o.optBoolean("open", false),
                        resolution = o.optString("resolution", "").ifBlank { null },
                        createdAtMs = o.optLong("createdAtMs", System.currentTimeMillis())
                    )
                )
            }
        }
    }

    private fun parseKnowledgeNodes(arr: JSONArray?): List<KnowledgeNode> {
        if (arr == null) return emptyList()
        return buildList {
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                add(
                    KnowledgeNode(
                        id = o.optInt("id", i + 1),
                        scopeId = o.optString("scopeId", DEFAULT_SCOPE).ifBlank { DEFAULT_SCOPE },
                        kind = o.optString("kind", "fact"),
                        title = o.optString("title", ""),
                        detail = o.optString("detail", ""),
                        createdAtMs = o.optLong("createdAtMs", System.currentTimeMillis())
                    )
                )
            }
        }
    }

    private fun parseFlowchartSteps(arr: JSONArray?): List<FlowchartStep> {
        if (arr == null) return emptyList()
        return buildList {
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                add(
                    FlowchartStep(
                        id = o.optInt("id", i + 1),
                        scopeId = o.optString("scopeId", DEFAULT_SCOPE).ifBlank { DEFAULT_SCOPE },
                        title = o.optString("title", ""),
                        status = o.optString("status", "open"),
                        createdAtMs = o.optLong("createdAtMs", System.currentTimeMillis())
                    )
                )
            }
        }
    }

    private fun jsonArrayToList(arr: JSONArray?): List<String> {
        if (arr == null) return emptyList()
        return buildList {
            for (i in 0 until arr.length()) {
                val s = arr.optString(i, "")
                if (s.isNotBlank()) add(s)
            }
        }
    }

    companion object {
        const val DEFAULT_SCOPE = "default"
    }
}
