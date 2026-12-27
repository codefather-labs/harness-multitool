package dev.ultimatool.android.harness

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class LocalJournalEntry(
    val id: Int,
    val category: String,
    val body: String,
    val flags: List<String> = emptyList(),
    val tags: List<String> = emptyList(),
    val open: Boolean = true,
    val resolution: String? = null,
    val createdAtMs: Long = System.currentTimeMillis()
)

/**
 * On-device persisted Harness Journal for Android (`context.filesDir/journal.json`),
 * giving mobile users native access to decisions, findings, todos, and verifications
 * even completely offline without a remote daemon.
 */
class LocalJournalStore(
    private val file: File? = null
) {
    private val _entries = MutableStateFlow<List<LocalJournalEntry>>(load())
    val entries: StateFlow<List<LocalJournalEntry>> = _entries.asStateFlow()

    fun add(
        category: String,
        body: String,
        flags: List<String> = emptyList(),
        tags: List<String> = emptyList()
    ): LocalJournalEntry {
        val nextId = (_entries.value.maxOfOrNull { it.id } ?: 0) + 1
        val entry = LocalJournalEntry(
            id = nextId,
            category = category.trim().ifBlank { "note" },
            body = body.trim(),
            flags = flags,
            tags = tags,
            open = flags.any { it == "todo" || it == "question" || it == "problem" }
        )
        _entries.value = listOf(entry) + _entries.value
        save()
        return entry
    }

    fun close(id: Int, resolution: String) {
        _entries.value = _entries.value.map { e ->
            if (e.id != id) e else e.copy(open = false, resolution = resolution.trim())
        }
        save()
    }

    fun search(query: String): List<LocalJournalEntry> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return _entries.value
        return _entries.value.filter { e ->
            e.body.lowercase().contains(q) ||
                e.category.lowercase().contains(q) ||
                e.tags.any { it.lowercase().contains(q) } ||
                e.flags.any { it.lowercase().contains(q) }
        }
    }

    private fun load(): List<LocalJournalEntry> {
        val f = file ?: return emptyList()
        if (!f.isFile) return emptyList()
        return runCatching {
            val arr = JSONArray(f.readText(Charsets.UTF_8))
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    add(
                        LocalJournalEntry(
                            id = o.optInt("id", i + 1),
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
        }.getOrDefault(emptyList())
    }

    private fun save() {
        val f = file ?: return
        runCatching {
            f.parentFile?.mkdirs()
            val arr = JSONArray()
            for (e in _entries.value) {
                arr.put(
                    JSONObject()
                        .put("id", e.id)
                        .put("category", e.category)
                        .put("body", e.body)
                        .put("flags", JSONArray(e.flags))
                        .put("tags", JSONArray(e.tags))
                        .put("open", e.open)
                        .put("resolution", e.resolution ?: "")
                        .put("createdAtMs", e.createdAtMs)
                )
            }
            f.writeText(arr.toString(), Charsets.UTF_8)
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
}
