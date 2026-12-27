package dev.ultimatool.android.debug

import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

data class DebugStatusSnapshot(
    val activeMode: String,
    val terminalStatus: String,
    val vmProfileCount: Int,
    val stepDebugEnabled: Boolean,
    val approvedSteps: Int
)

class DebugRouter(
    private val isDebugBuild: Boolean,
    private val debugModeEnv: String? = System.getenv("MULTITOOL_DEBUG_MODE"),
    private val stepDebugEnv: String? = System.getenv("MULTITOOL_STEP_DEBUG"),
    private val bearerToken: String,
    private val maxRequestsPerSecond: Int = 10,
    private val statusProvider: () -> DebugStatusSnapshot,
    private val onApprove: () -> Unit = {},
    private val callbackEmitter: (String, String) -> Unit = { label, text ->
        DebugCallbackClient.emit(label, text)
    }
) {
    private val running = AtomicBoolean(false)
    private var serverSocket: ServerSocket? = null
    private val approvedCount = AtomicInteger(0)

    private var windowStartMs = 0L
    private var windowCount = 0

    val port: Int
        get() = serverSocket?.localPort ?: -1

    val isEnabledByGate: Boolean
        get() = isDebugBuild && debugModeEnv == "1"

    val isStepDebugEnabled: Boolean
        get() = stepDebugEnv == "1"

    fun start(bindPort: Int = 0): Boolean {
        if (!isEnabledByGate) return false
        if (!running.compareAndSet(false, true)) return false

        val server = ServerSocket(bindPort, 8, InetAddress.getByName("127.0.0.1"))
        serverSocket = server
        callbackEmitter("e2e:debug-router-up", "DebugRouter listening on 127.0.0.1:${server.localPort}")

        thread(name = "linuxbox-debug-router", isDaemon = true) {
            while (running.get()) {
                try {
                    val client = server.accept()
                    handleClient(client)
                } catch (_: Throwable) {
                    if (!running.get()) break
                }
            }
        }
        return true
    }

    fun stop() {
        running.set(false)
        try {
            serverSocket?.close()
        } catch (_: Throwable) {
        } finally {
            serverSocket = null
        }
    }

    private fun handleClient(socket: Socket) {
        socket.use { sock ->
            sock.soTimeout = 3000
            val reader = BufferedReader(InputStreamReader(sock.getInputStream(), Charsets.UTF_8))
            val writer = OutputStreamWriter(sock.getOutputStream(), Charsets.UTF_8)

            val requestLine = reader.readLine() ?: return
            val parts = requestLine.split(" ")
            if (parts.size < 2) {
                writeResponse(writer, 400, "Bad Request", """{"error":"bad_request"}""")
                return
            }
            val method = parts[0]
            val path = parts[1].substringBefore('?')

            val headers = mutableMapOf<String, String>()
            while (true) {
                val line = reader.readLine() ?: break
                if (line.isEmpty()) break
                val colon = line.indexOf(':')
                if (colon > 0) {
                    headers[line.substring(0, colon).trim().lowercase()] =
                        line.substring(colon + 1).trim()
                }
            }

            if (!allowRequestNow()) {
                writeResponse(writer, 429, "Too Many Requests", """{"error":"rate_limited"}""")
                return
            }

            val auth = headers["authorization"]
            if (auth != "Bearer $bearerToken") {
                writeResponse(writer, 401, "Unauthorized", """{"error":"unauthorized"}""")
                return
            }

            when {
                method == "GET" && path == "/debug/status" -> {
                    val snap = statusProvider()
                    val body = """{"activeMode":${DebugCallbackClient.jsonEscape(snap.activeMode)},"terminalStatus":${DebugCallbackClient.jsonEscape(snap.terminalStatus)},"vmProfileCount":${snap.vmProfileCount},"stepDebugEnabled":${snap.stepDebugEnabled},"approvedSteps":${approvedCount.get()}}"""
                    writeResponse(writer, 200, "OK", body)
                }
                method == "POST" && path == "/debug/approve" -> {
                    val count = approvedCount.incrementAndGet()
                    onApprove()
                    writeResponse(writer, 200, "OK", """{"approved":true,"approvedSteps":$count}""")
                }
                else -> {
                    writeResponse(writer, 404, "Not Found", """{"error":"not_found"}""")
                }
            }
        }
    }

    @Synchronized
    private fun allowRequestNow(): Boolean {
        val now = System.currentTimeMillis()
        if (now - windowStartMs >= 1000L) {
            windowStartMs = now
            windowCount = 0
        }
        windowCount++
        return windowCount <= maxRequestsPerSecond
    }

    private fun writeResponse(
        writer: OutputStreamWriter,
        code: Int,
        reason: String,
        jsonBody: String
    ) {
        val bytes = jsonBody.toByteArray(Charsets.UTF_8)
        writer.write("HTTP/1.1 $code $reason\r\n")
        writer.write("Content-Type: application/json\r\n")
        writer.write("Content-Length: ${bytes.size}\r\n")
        writer.write("Connection: close\r\n\r\n")
        writer.write(jsonBody)
        writer.flush()
    }
}
