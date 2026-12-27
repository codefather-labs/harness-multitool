package dev.ultimatool.android.linux

import dev.ultimatool.android.debug.DebugCallbackClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.DataInputStream
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import kotlin.concurrent.thread

class AndroidNetBridgeTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    @Test
    fun dnsEndpointAndWebSocketTcpRelayEchoEndToEnd() {
        val callbacks = mutableListOf<String>()
        val server = DistroLocalHttpServer(tempFolder.newFolder("distros")) { label, text ->
            callbacks.add(label)
            DebugCallbackClient.emit(label, text)
        }
        server.start()

        val echoServer = ServerSocket(0, 4, InetAddress.getByName("127.0.0.1"))
        val echoPort = echoServer.localPort
        val echoThread = thread(name = "tcp-echo", isDaemon = true) {
            try {
                echoServer.accept().use { sock ->
                    val buf = ByteArray(1024)
                    val n = sock.getInputStream().read(buf)
                    if (n > 0) {
                        sock.getOutputStream().write(buf, 0, n)
                        sock.getOutputStream().flush()
                    }
                }
            } catch (_: Throwable) {
            }
        }

        try {
            // 1. Test /dns?name=localhost
            val dnsConn = (URL("${server.baseUrl()}/dns?name=localhost").openConnection() as HttpURLConnection)
            assertEquals(200, dnsConn.responseCode)
            val dnsBody = dnsConn.inputStream.readBytes().toString(Charsets.UTF_8)
            assertTrue("Expected 127.0.0.1 in $dnsBody", dnsBody.contains("127.0.0.1"))
            dnsConn.disconnect()

            // 2. Test RFC 6455 WebSocket /tcp?host=127.0.0.1&port=echoPort
            Socket("127.0.0.1", server.port).use { ws ->
                ws.soTimeout = 5000
                val out = ws.getOutputStream()
                val req = buildString {
                    append("GET /tcp?host=127.0.0.1&port=$echoPort HTTP/1.1\r\n")
                    append("Host: 127.0.0.1:${server.port}\r\n")
                    append("Upgrade: websocket\r\n")
                    append("Connection: Upgrade\r\n")
                    append("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n")
                    append("Sec-WebSocket-Version: 13\r\n\r\n")
                }
                out.write(req.toByteArray(Charsets.ISO_8859_1))
                out.flush()

                val din = DataInputStream(ws.getInputStream())
                val statusLine = readLine(din)
                assertTrue("Expected 101 Switching Protocols, got $statusLine", statusLine.contains("101"))
                while (readLine(din).isNotEmpty()) { /* consume headers */ }

                // Send masked binary frame: "HELLO_LINUXBOX_TCP"
                val msg = "HELLO_LINUXBOX_TCP".toByteArray(Charsets.UTF_8)
                val mask = byteArrayOf(0x12, 0x34, 0x56, 0x78)
                out.write(0x82) // FIN + binary
                out.write(0x80 or msg.size) // MASK + len
                out.write(mask)
                val masked = ByteArray(msg.size) { i -> (msg[i].toInt() xor mask[i and 3].toInt()).toByte() }
                out.write(masked)
                out.flush()

                // Read unmasked binary frame back
                val b0 = din.readUnsignedByte()
                val b1 = din.readUnsignedByte()
                assertEquals(0x82, b0)
                val len = b1 and 0x7F
                val echoed = ByteArray(len)
                din.readFully(echoed)
                assertEquals("HELLO_LINUXBOX_TCP", echoed.toString(Charsets.UTF_8))
            }

            echoThread.join(2000)
            assertEquals(listOf("net:dns-ok", "net:tcp-relay-ok"), callbacks)
        } finally {
            echoServer.close()
            server.stop()
        }
    }

    private fun readLine(din: DataInputStream): String {
        val sb = StringBuilder()
        while (true) {
            val c = din.read()
            if (c < 0 || c == '\n'.code) {
                if (sb.isNotEmpty() && sb[sb.length - 1] == '\r') sb.deleteCharAt(sb.length - 1)
                return sb.toString()
            }
            sb.append(c.toChar())
        }
    }
}
