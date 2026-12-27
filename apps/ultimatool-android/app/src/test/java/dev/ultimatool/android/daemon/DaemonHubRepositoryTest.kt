package dev.ultimatool.android.daemon

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class DaemonHubRepositoryTest {
    @Test
    fun persistsMultipleRemoteDaemonsAndPreservesLocalDaemon() {
        val dir = Files.createTempDirectory("ultimatool-hub").toFile()
        val file = File(dir, "daemons.json")

        val repo = DaemonHubRepository(file)
        assertEquals(1, repo.daemons.value.size)
        assertTrue(repo.daemons.value[0].isLocal)

        val pc1 = repo.addRemoteDaemon("Linux Server", "192.168.0.102:40725", "tok-1")
        val pc2 = repo.addRemoteDaemon("Windows PC", "https://win.example.com", "tok-2")
        assertEquals("http://192.168.0.102:40725", pc1.baseUrl)
        assertEquals("https://win.example.com", pc2.baseUrl)
        assertEquals(3, repo.daemons.value.size)

        repo.selectDaemon(pc1.id)
        assertEquals(pc1.id, repo.activeDaemon().id)

        // Local daemon cannot be removed
        repo.removeRemoteDaemon(DaemonHubRepository.LOCAL_DAEMON_ID)
        assertEquals(3, repo.daemons.value.size)

        // Reload from disk verifies persistence
        val reloaded = DaemonHubRepository(file)
        assertEquals(3, reloaded.daemons.value.size)
        assertEquals("Linux Server", reloaded.daemons.value[1].name)
        assertEquals("Windows PC", reloaded.daemons.value[2].name)

        reloaded.removeRemoteDaemon(pc1.id)
        assertEquals(2, reloaded.daemons.value.size)
    }
}
