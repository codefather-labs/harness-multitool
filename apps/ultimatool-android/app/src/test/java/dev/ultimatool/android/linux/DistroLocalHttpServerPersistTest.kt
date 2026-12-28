package dev.ultimatool.android.linux

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.file.Files

class DistroLocalHttpServerPersistTest {
    @Test
    fun putsAndGetsPersistedArchiveOverLoopbackHttp() {
        val dir = Files.createTempDirectory("ultimatool-persist").toFile()
        val distrosDir = File(dir, "distros").apply { mkdirs() }
        val persistDir = File(dir, "persist")
        val server = DistroLocalHttpServer(distrosDir, persistDir)
        server.start()
        try {
            val payload = "oauth-token-and-config-payload-12345".toByteArray(Charsets.UTF_8)
            val putConn = (URL(server.persistUrl("auth-configs.tar.gz")).openConnection() as HttpURLConnection).apply {
                requestMethod = "PUT"
                doOutput = true
                setFixedLengthStreamingMode(payload.size)
            }
            putConn.outputStream.use { it.write(payload) }
            assertEquals(200, putConn.responseCode)
            putConn.disconnect()

            val getConn = (URL(server.persistUrl("auth-configs.tar.gz")).openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
            }
            assertEquals(200, getConn.responseCode)
            val downloaded = getConn.inputStream.use { it.readBytes() }
            getConn.disconnect()

            assertArrayEquals(payload, downloaded)

            // Also verify chunked streaming PUT (used by `tar | curl -X PUT --data-binary @-`)
            val chunkedPayload = "chunked-tar-stream-abcde-1234567890".toByteArray(Charsets.UTF_8)
            val chunkConn = (URL(server.persistUrl("home-bins.tar.gz")).openConnection() as HttpURLConnection).apply {
                requestMethod = "PUT"
                doOutput = true
                setChunkedStreamingMode(8)
            }
            chunkConn.outputStream.use { it.write(chunkedPayload) }
            assertEquals(200, chunkConn.responseCode)
            chunkConn.disconnect()

            val getChunk = (URL(server.persistUrl("home-bins.tar.gz")).openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
            }
            assertEquals(200, getChunk.responseCode)
            val downloadedChunked = getChunk.inputStream.use { it.readBytes() }
            getChunk.disconnect()
            assertArrayEquals(chunkedPayload, downloadedChunked)
        } finally {
            server.stop()
        }
    }
}
