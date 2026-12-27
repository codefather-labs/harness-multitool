package dev.ultimatool.android.harness

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class LocalJournalStoreTest {
    @Test
    fun addsSearchesClosesAndPersistsEntries() {
        val dir = Files.createTempDirectory("ultimatool-journal").toFile()
        val file = File(dir, "journal.json")

        val store = LocalJournalStore(file)
        val e1 = store.add("decision", "Use embedded Linux 7.3+ kernel", listOf("specification"), listOf("linux", "con-253"))
        val e2 = store.add("todo", "Verify Samsung Wi-Fi ADB deploy", listOf("todo"), listOf("samsung"))

        assertEquals(2, store.entries.value.size)
        assertTrue(e2.open)
        assertEquals(1, store.search("samsung").size)

        store.close(e2.id, "Installed and verified")
        val reloaded = LocalJournalStore(file)
        assertEquals(2, reloaded.entries.value.size)
        val closed = reloaded.entries.value.first { it.id == e2.id }
        assertFalse(closed.open)
        assertEquals("Installed and verified", closed.resolution)
        assertEquals(e1.id, reloaded.entries.value.last().id)
    }
}
