package dev.ultimatool.android.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class LocalJournalStoreTest {
    @Test
    fun addsSearchesClosesAndPersistsScopedJournalGraphAndFlowcharts() {
        val dir = Files.createTempDirectory("ultimatool-journal").toFile()
        val file = File(dir, "journal.json")

        val store = LocalJournalStore(file)
        val e1 = store.add(
            category = "decision",
            body = "Use embedded Linux 7.3+ kernel",
            flags = listOf("specification"),
            tags = listOf("linux", "con-253"),
            scopeId = "local:s1"
        )
        val e2 = store.add(
            category = "todo",
            body = "Verify Samsung Wi-Fi ADB deploy",
            flags = listOf("todo"),
            tags = listOf("samsung"),
            scopeId = "remote:pc1:agent9"
        )
        val n1 = store.addKnowledgeNode("local:s1", "decision", "19-Tab Settings", "Matches desktop")
        val f1 = store.addFlowchartStep("local:s1", "Implement 19 tabs")
        val f2 = store.addFlowchartStep("remote:pc1:agent9", "Sync remote chat")

        assertEquals(2, store.entries.value.size)
        assertEquals(1, store.entriesForScope("local:s1").size)
        assertEquals(1, store.entriesForScope("remote:pc1:agent9").size)
        assertTrue(e2.open)
        assertEquals(1, store.search("samsung", scopeId = "remote:pc1:agent9").size)
        assertEquals(0, store.search("samsung", scopeId = "local:s1").size)

        store.close(e2.id, "Installed and verified")
        store.setFlowchartStepStatus(f1.id, "done")

        val reloaded = LocalJournalStore(file)
        assertEquals(2, reloaded.entries.value.size)
        val closed = reloaded.entries.value.first { it.id == e2.id }
        assertFalse(closed.open)
        assertEquals("Installed and verified", closed.resolution)
        assertEquals(e1.id, reloaded.entriesForScope("local:s1").single().id)

        assertEquals(1, reloaded.knowledgeNodesForScope("local:s1").size)
        assertEquals(n1.title, reloaded.knowledgeNodesForScope("local:s1").single().title)
        assertEquals(0, reloaded.knowledgeNodesForScope("remote:pc1:agent9").size)

        assertEquals("done", reloaded.flowchartStepsForScope("local:s1").single().status)
        assertEquals(f2.title, reloaded.flowchartStepsForScope("remote:pc1:agent9").single().title)
    }

    @Test
    fun loadsLegacyArrayFormatWithDefaultScope() {
        val dir = Files.createTempDirectory("ultimatool-journal-legacy").toFile()
        val file = File(dir, "journal.json")
        file.writeText(
            """[{"id":1,"category":"note","body":"Legacy entry","flags":[],"tags":[],"open":false}]""",
            Charsets.UTF_8
        )

        val loaded = LocalJournalStore(file)
        assertEquals(1, loaded.entries.value.size)
        assertEquals(LocalJournalStore.DEFAULT_SCOPE, loaded.entries.value.first().scopeId)
        assertEquals("Legacy entry", loaded.entries.value.first().body)
    }
}
