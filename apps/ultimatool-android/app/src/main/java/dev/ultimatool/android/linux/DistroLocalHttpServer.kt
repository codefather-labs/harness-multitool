package dev.ultimatool.android.linux

import dev.ultimatool.android.debug.DebugCallbackClient
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

class DistroLocalHttpServer(
    distrosDir: File,
    private val persistDir: File = File(distrosDir.parentFile ?: distrosDir, "persist"),
    private val callbackEmitter: (String, String) -> Unit = { label, text ->
        DebugCallbackClient.emitAsync(label, text)
    }
) {
    companion object {
        private const val WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
    }

    private val handler = DistroRangeAssetHandler(distrosDir)
    private val running = AtomicBoolean(false)
    private val dnsCallbackSent = AtomicBoolean(false)
    private val tcpCallbackSent = AtomicBoolean(false)
    private var serverSocket: ServerSocket? = null

    val port: Int
        get() = serverSocket?.localPort ?: -1

    fun baseUrl(): String = "http://127.0.0.1:$port"

    /**
     * Base URL reachable from inside the embedded `unkernel` Linux guest:
     * `127.0.0.1` is the guest loopback and `10.0.2.2` is `unkernel`'s internal virtual gateway,
     * neither of which routes to `androidNet.ts`. `198.18.0.2` (RFC 2544) routes out through
     * `androidNet.ts` `/tcp` WebSocket relay, which maps `198.18.0.2` -> Android host `127.0.0.1`.
     */
    fun guestHostBaseUrl(): String = "http://198.18.0.2:$port"

    fun distroUrl(fileName: String): String = "${baseUrl()}/distros/$fileName"

    fun persistUrl(name: String): String = "${baseUrl()}/persist/$name"

    fun persistFile(name: String): File = File(persistDir, sanitizePersistName(name))

    private fun sanitizePersistName(raw: String): String {
        val leaf = raw.replace('\\', '/').substringAfterLast('/').trim()
        require(leaf.isNotEmpty() && leaf.all { it.isLetterOrDigit() || it in "._-" }) {
            "Invalid persist name: $raw"
        }
        return leaf
    }

    fun start(): Int {
        if (running.get() && serverSocket != null) return port
        val server = ServerSocket(0, 32, InetAddress.getByName("127.0.0.1"))
        serverSocket = server
        running.set(true)
        thread(name = "distro-http-accept", isDaemon = true) {
            while (running.get()) {
                try {
                    val client = server.accept()
                    thread(name = "distro-http-conn", isDaemon = true) {
                        handleClient(client)
                    }
                } catch (_: Throwable) {
                    if (!running.get()) break
                }
            }
        }
        return server.localPort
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
        try {
            socket.soTimeout = 15000
            val rawIn = BufferedInputStream(socket.getInputStream())
            val out = BufferedOutputStream(socket.getOutputStream())

            val requestLine = readHttpLine(rawIn) ?: run {
                socket.close()
                return
            }
            val parts = requestLine.split(" ")
            if (parts.size < 2) {
                socket.close()
                return
            }
            val method = parts[0]
            val fullTarget = parts[1]
            val path = fullTarget.substringBefore('?')
            val query = parseQuery(fullTarget.substringAfter('?', ""))

            val headers = mutableMapOf<String, String>()
            while (true) {
                val line = readHttpLine(rawIn) ?: break
                if (line.isEmpty()) break
                val colon = line.indexOf(':')
                if (colon > 0) {
                    headers[line.substring(0, colon).trim().lowercase()] =
                        line.substring(colon + 1).trim()
                }
            }

            if (method.equals("OPTIONS", ignoreCase = true)) {
                val resp = buildString {
                    append("HTTP/1.1 204 No Content\r\n")
                    append("Access-Control-Allow-Origin: *\r\n")
                    append("Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n")
                    append("Access-Control-Allow-Headers: Range, If-Range, Cache-Control\r\n")
                    append("Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges, ETag\r\n")
                    append("Connection: close\r\n\r\n")
                }
                out.write(resp.toByteArray(Charsets.ISO_8859_1))
                out.flush()
                socket.close()
                return
            }

            if (path == "/dns") {
                handleDns(query["name"].orEmpty(), out)
                socket.close()
                return
            }

            if (path == "/tcp" && headers["upgrade"]?.equals("websocket", ignoreCase = true) == true) {
                handleWebSocketTcpRelay(socket, rawIn, out, headers["sec-websocket-key"].orEmpty(), query)
                return
            }

            if (path.startsWith("/persist/")) {
                socket.soTimeout = 120_000
                handlePersist(method, path.removePrefix("/persist/"), headers, rawIn, out)
                socket.close()
                return
            }

            val fileName = if (path.startsWith("/distros/")) path.removePrefix("/distros/") else ""
            val slice = handler.handle(fileName, method, headers["range"])
            if (slice == null) {
                val resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
                out.write(resp.toByteArray(Charsets.ISO_8859_1))
                out.flush()
                socket.close()
                return
            }

            val headerBlock = buildString {
                append("HTTP/1.1 ${slice.statusCode} ${slice.reasonPhrase}\r\n")
                append("Content-Type: ${slice.mimeType}\r\n")
                slice.headers.forEach { (k, v) -> append("$k: $v\r\n") }
                append("Connection: close\r\n\r\n")
            }
            out.write(headerBlock.toByteArray(Charsets.ISO_8859_1))
            if (!method.equals("HEAD", ignoreCase = true)) {
                slice.body.use { stream ->
                    val buf = ByteArray(32 * 1024)
                    while (true) {
                        val n = stream.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                    }
                }
            } else {
                slice.body.close()
            }
            out.flush()
            socket.close()
        } catch (_: Throwable) {
            try {
                socket.close()
            } catch (_: Throwable) {
            }
        }
    }

    private fun handlePersist(
        method: String,
        rawName: String,
        headers: Map<String, String>,
        rawIn: BufferedInputStream,
        out: BufferedOutputStream
    ) {
        val safeName = runCatching { sanitizePersistName(rawName) }.getOrNull()
        if (safeName == null) {
            val resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            out.write(resp.toByteArray(Charsets.ISO_8859_1))
            out.flush()
            return
        }
        persistDir.mkdirs()
        val target = File(persistDir, safeName)
        when (method.uppercase()) {
            "PUT", "POST" -> {
                if (headers["expect"]?.contains("100-continue", ignoreCase = true) == true) {
                    out.write("HTTP/1.1 100 Continue\r\n\r\n".toByteArray(Charsets.ISO_8859_1))
                    out.flush()
                }
                val contentLength = headers["content-length"]?.toLongOrNull() ?: -1L
                val isChunked = headers["transfer-encoding"]?.contains("chunked", ignoreCase = true) == true
                val tmp = File(persistDir, "$safeName.${System.nanoTime()}.tmp")
                var complete = true
                try {
                    tmp.outputStream().use { fos ->
                        if (isChunked) {
                            while (true) {
                                val sizeLine = readHttpLine(rawIn)?.trim()?.substringBefore(';') ?: run {
                                    complete = false
                                    break
                                }
                                val chunkSize = sizeLine.toIntOrNull(16) ?: run {
                                    complete = false
                                    break
                                }
                                if (chunkSize <= 0) {
                                    readHttpLine(rawIn) // trailing CRLF
                                    break
                                }
                                var remaining = chunkSize
                                val buf = ByteArray(32 * 1024)
                                while (remaining > 0) {
                                    val n = rawIn.read(buf, 0, minOf(buf.size, remaining))
                                    if (n <= 0) {
                                        complete = false
                                        break
                                    }
                                    fos.write(buf, 0, n)
                                    remaining -= n
                                }
                                if (!complete) break
                                readHttpLine(rawIn) // chunk CRLF
                            }
                        } else if (contentLength >= 0L) {
                            var remaining = contentLength
                            val buf = ByteArray(32 * 1024)
                            while (remaining > 0L) {
                                val n = rawIn.read(buf, 0, minOf(buf.size.toLong(), remaining).toInt())
                                if (n <= 0) {
                                    complete = false
                                    break
                                }
                                fos.write(buf, 0, n)
                                remaining -= n
                            }
                            if (remaining != 0L) complete = false
                        } else {
                            val buf = ByteArray(32 * 1024)
                            while (true) {
                                val n = rawIn.read(buf)
                                if (n <= 0) break
                                fos.write(buf, 0, n)
                            }
                        }
                    }
                    if (!complete || (contentLength >= 0L && tmp.length() != contentLength)) {
                        tmp.delete()
                        val resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        out.write(resp.toByteArray(Charsets.ISO_8859_1))
                        out.flush()
                        return
                    }
                    if (tmp.length() > 0L) {
                        if (target.exists()) target.delete()
                        tmp.renameTo(target)
                    } else {
                        tmp.delete()
                    }
                    val body = """{"ok":true,"bytes":${target.length()}}""".toByteArray(Charsets.UTF_8)
                    val header = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n"
                    out.write(header.toByteArray(Charsets.ISO_8859_1))
                    out.write(body)
                    out.flush()
                } catch (_: Throwable) {
                    tmp.delete()
                    val resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    out.write(resp.toByteArray(Charsets.ISO_8859_1))
                    out.flush()
                }
            }
            "GET", "HEAD" -> {
                if (!target.isFile || target.length() == 0L) {
                    val resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    out.write(resp.toByteArray(Charsets.ISO_8859_1))
                    out.flush()
                    return
                }
                val header = "HTTP/1.1 200 OK\r\nContent-Type: application/gzip\r\nContent-Length: ${target.length()}\r\nConnection: close\r\n\r\n"
                out.write(header.toByteArray(Charsets.ISO_8859_1))
                if (method.equals("GET", ignoreCase = true)) {
                    target.inputStream().use { fis ->
                        val buf = ByteArray(32 * 1024)
                        while (true) {
                            val n = fis.read(buf)
                            if (n <= 0) break
                            out.write(buf, 0, n)
                        }
                    }
                }
                out.flush()
            }
            else -> {
                val resp = "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                out.write(resp.toByteArray(Charsets.ISO_8859_1))
                out.flush()
            }
        }
    }

    private fun handleDns(name: String, out: OutputStream) {
        val cleaned = name.trim()
        val ips = if (cleaned.isEmpty()) {
            emptyList()
        } else {
            try {
                InetAddress.getAllByName(cleaned)
                    .filterIsInstance<Inet4Address>()
                    .mapNotNull { it.hostAddress }
                    .distinct()
            } catch (_: Throwable) {
                emptyList()
            }
        }
        val body = ips.joinToString(prefix = "[", postfix = "]", separator = ",") {
            DebugCallbackClient.jsonEscape(it)
        }
        val bytes = body.toByteArray(Charsets.UTF_8)
        val resp = buildString {
            append("HTTP/1.1 200 OK\r\n")
            append("Content-Type: application/json\r\n")
            append("Content-Length: ${bytes.size}\r\n")
            append("Access-Control-Allow-Origin: *\r\n")
            append("Connection: close\r\n\r\n")
        }
        out.write(resp.toByteArray(Charsets.ISO_8859_1))
        out.write(bytes)
        out.flush()
        if (ips.isNotEmpty() && dnsCallbackSent.compareAndSet(false, true)) {
            callbackEmitter("net:dns-ok", "Resolved $cleaned -> ${ips.first()}")
        }
    }

    private fun handleWebSocketTcpRelay(
        clientSock: Socket,
        clientIn: InputStream,
        clientOut: OutputStream,
        wsKey: String,
        query: Map<String, String>
    ) {
        val host = query["host"].orEmpty().trim()
        val remotePort = query["port"]?.toIntOrNull() ?: -1
        if (wsKey.isBlank() || host.isBlank() || remotePort !in 1..65535) {
            val err = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            clientOut.write(err.toByteArray(Charsets.ISO_8859_1))
            clientOut.flush()
            clientSock.close()
            return
        }

        val resolvedHost = if (host == "198.18.0.2" || host == "10.0.2.2") "127.0.0.1" else host
        val remoteSock = Socket()
        try {
            remoteSock.connect(InetSocketAddress(resolvedHost, remotePort), 10000)
            remoteSock.tcpNoDelay = true
        } catch (_: Throwable) {
            val err = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            clientOut.write(err.toByteArray(Charsets.ISO_8859_1))
            clientOut.flush()
            clientSock.close()
            return
        }

        val acceptHash = MessageDigest.getInstance("SHA-1")
            .digest((wsKey + WS_GUID).toByteArray(Charsets.ISO_8859_1))
        val acceptKey = Base64.getEncoder().encodeToString(acceptHash)
        val upgradeResp = buildString {
            append("HTTP/1.1 101 Switching Protocols\r\n")
            append("Upgrade: websocket\r\n")
            append("Connection: Upgrade\r\n")
            append("Sec-WebSocket-Accept: $acceptKey\r\n\r\n")
        }
        clientOut.write(upgradeResp.toByteArray(Charsets.ISO_8859_1))
        clientOut.flush()
        clientSock.soTimeout = 0

        if (tcpCallbackSent.compareAndSet(false, true)) {
            callbackEmitter("net:tcp-relay-ok", "WebSocket TCP relay connected to $host:$remotePort")
        }

        val wsWriteLock = Any()
        val remoteOut = remoteSock.getOutputStream()
        val remoteIn = remoteSock.getInputStream()

        val downThread = thread(name = "ws-tcp-down", isDaemon = true) {
            try {
                val buf = ByteArray(16 * 1024)
                while (true) {
                    val n = remoteIn.read(buf)
                    if (n <= 0) break
                    synchronized(wsWriteLock) {
                        writeWsFrame(clientOut, opcode = 0x2, payload = buf, length = n)
                    }
                }
                synchronized(wsWriteLock) {
                    writeWsFrame(clientOut, opcode = 0x8, payload = ByteArray(0), length = 0)
                }
            } catch (_: Throwable) {
            } finally {
                try {
                    clientSock.close()
                } catch (_: Throwable) {
                }
            }
        }

        try {
            val din = DataInputStream(clientIn)
            while (true) {
                val b0 = din.read()
                if (b0 < 0) break
                val b1 = din.read()
                if (b1 < 0) break
                val opcode = b0 and 0x0F
                val masked = (b1 and 0x80) != 0
                var len = (b1 and 0x7F).toLong()
                if (len == 126L) {
                    len = din.readUnsignedShort().toLong()
                } else if (len == 127L) {
                    len = din.readLong()
                }
                val mask = if (masked) ByteArray(4).also { din.readFully(it) } else null
                if (len > 4 * 1024 * 1024) break
                val payload = ByteArray(len.toInt())
                din.readFully(payload)
                if (mask != null) {
                    for (i in payload.indices) {
                        payload[i] = (payload[i].toInt() xor mask[i and 3].toInt()).toByte()
                    }
                }
                when (opcode) {
                    0x2, 0x1, 0x0 -> {
                        remoteOut.write(payload)
                        remoteOut.flush()
                    }
                    0x9 -> {
                        synchronized(wsWriteLock) {
                            writeWsFrame(clientOut, opcode = 0xA, payload = payload, length = payload.size)
                        }
                    }
                    0x8 -> {
                        try {
                            remoteSock.shutdownOutput()
                        } catch (_: Throwable) {
                        }
                        break
                    }
                }
            }
        } catch (_: Throwable) {
        } finally {
            try {
                remoteSock.close()
            } catch (_: Throwable) {
            }
            try {
                clientSock.close()
            } catch (_: Throwable) {
            }
            downThread.interrupt()
        }
    }

    private fun writeWsFrame(out: OutputStream, opcode: Int, payload: ByteArray, length: Int) {
        out.write(0x80 or (opcode and 0x0F))
        when {
            length < 126 -> out.write(length)
            length <= 65535 -> {
                out.write(126)
                out.write((length ushr 8) and 0xFF)
                out.write(length and 0xFF)
            }
            else -> {
                out.write(127)
                for (shift in 56 downTo 0 step 8) {
                    out.write(((length.toLong() ushr shift) and 0xFF).toInt())
                }
            }
        }
        if (length > 0) out.write(payload, 0, length)
        out.flush()
    }

    private fun readHttpLine(input: InputStream): String? {
        val sb = StringBuilder()
        while (true) {
            val ch = input.read()
            if (ch < 0) return if (sb.isEmpty()) null else sb.toString()
            if (ch == '\n'.code) {
                if (sb.isNotEmpty() && sb[sb.length - 1] == '\r') {
                    sb.deleteCharAt(sb.length - 1)
                }
                return sb.toString()
            }
            sb.append(ch.toChar())
        }
    }

    private fun parseQuery(qs: String): Map<String, String> {
        if (qs.isBlank()) return emptyMap()
        val map = mutableMapOf<String, String>()
        qs.split('&').forEach { pair ->
            val eq = pair.indexOf('=')
            if (eq > 0) {
                val k = URLDecoder.decode(pair.substring(0, eq), "UTF-8")
                val v = URLDecoder.decode(pair.substring(eq + 1), "UTF-8")
                map[k] = v
            }
        }
        return map
    }
}
