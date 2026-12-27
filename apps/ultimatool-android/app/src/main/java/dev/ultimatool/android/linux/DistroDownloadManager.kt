package dev.ultimatool.android.linux

import dev.ultimatool.android.debug.DebugCallbackClient
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

enum class DistroInstallStage {
    DOWNLOADING,
    VERIFYING,
    FINALIZING,
    DONE,
    ERROR
}

data class DistroInstallProgress(
    val distroId: String,
    val stage: DistroInstallStage,
    val bytesRead: Long,
    val totalBytes: Long,
    val message: String = ""
) {
    val fraction: Float
        get() = when {
            stage == DistroInstallStage.DONE -> 1f
            totalBytes > 0L -> (bytesRead.toDouble() / totalBytes.toDouble()).toFloat().coerceIn(0f, 1f)
            else -> 0f
        }

    val percent: Int
        get() = (fraction * 100f).toInt().coerceIn(0, 100)
}

data class DistroSpec(
    val id: String,
    val displayName: String,
    val subtitle: String,
    val fileName: String?,
    val downloadUrl: String?,
    val sizeBytes: Long,
    val expectedSha256: String?
)

object DistroCatalog {
    private const val RELEASE_BASE =
        "https://github.com/pithings/unkernel/releases/download/v0.3.0-261211-8c60aa6"

    val BASE = DistroSpec(
        id = "base",
        displayName = "Base Linux 7.3",
        subtitle = "Built-in offline kernel + BusyBox",
        fileName = null,
        downloadUrl = null,
        sizeBytes = 0L,
        expectedSha256 = null
    )

    val ALPINE = DistroSpec(
        id = "alpine",
        displayName = "Alpine Linux 3.24",
        subtitle = "Lightweight apk • 4 MB erofs",
        fileName = "alpine.erofs",
        downloadUrl = "$RELEASE_BASE/alpine.erofs",
        sizeBytes = 4_046_848L,
        expectedSha256 = "562fe5903b78ff621cb06ba89c16a07a62eb951fbbad3a2873975a09541c28bc"
    )

    val DEBIAN = DistroSpec(
        id = "debian",
        displayName = "Debian 13 (Ubuntu/apt)",
        subtitle = "Full apt / .deb userland • 78 MB erofs",
        fileName = "debian.erofs",
        downloadUrl = "$RELEASE_BASE/debian.erofs",
        sizeBytes = 77_791_232L,
        expectedSha256 = "15c80aff5089bf6cbcd82964bcecafa1bea5086aa526170bcbd4974b947cdf78"
    )

    val ALL: List<DistroSpec> = listOf(BASE, ALPINE, DEBIAN)
}

class DistroDownloadManager(
    private val cacheDir: File,
    private val callbackEmitter: (String, String) -> Unit = { label, text ->
        DebugCallbackClient.emit(label, text)
    }
) {
    companion object {
        private const val BUFFER_SIZE = 32 * 1024
        private const val PROGRESS_EMIT_STEP_BYTES = 64 * 1024L
    }

    fun cachedFile(spec: DistroSpec): File? {
        val name = spec.fileName ?: return null
        val file = File(cacheDir, name)
        return if (file.exists() && file.length() > 0) file else null
    }

    fun installFromStream(
        spec: DistroSpec,
        source: InputStream,
        totalBytesOverride: Long = spec.sizeBytes,
        onProgress: (DistroInstallProgress) -> Unit = {}
    ): File {
        val fileName = requireNotNull(spec.fileName) { "Distro ${spec.id} is built-in and has no image file" }
        val expectedHash = requireNotNull(spec.expectedSha256) { "Distro ${spec.id} has no SHA-256" }
        val totalBytes = if (totalBytesOverride > 0L) totalBytesOverride else spec.sizeBytes
        cacheDir.mkdirs()

        val tempFile = File(cacheDir, "$fileName.tmp")
        val finalFile = File(cacheDir, fileName)
        val digest = MessageDigest.getInstance("SHA-256")
        var bytesRead = 0L
        var lastReportedBytes = -PROGRESS_EMIT_STEP_BYTES
        var lastCallbackQuartile = 0

        try {
            callbackEmitter(
                "app:distro-start",
                "Starting install '${spec.id}' (${totalBytes} bytes)"
            )
            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.DOWNLOADING,
                    bytesRead = 0L,
                    totalBytes = totalBytes,
                    message = "Downloading ${spec.displayName}..."
                )
            )
            tempFile.outputStream().use { out ->
                val buf = ByteArray(BUFFER_SIZE)
                while (true) {
                    val n = source.read(buf)
                    if (n <= 0) break
                    out.write(buf, 0, n)
                    digest.update(buf, 0, n)
                    bytesRead += n
                    if (bytesRead - lastReportedBytes >= PROGRESS_EMIT_STEP_BYTES) {
                        lastReportedBytes = bytesRead
                        val progress = DistroInstallProgress(
                            distroId = spec.id,
                            stage = DistroInstallStage.DOWNLOADING,
                            bytesRead = bytesRead,
                            totalBytes = totalBytes,
                            message = "Downloading..."
                        )
                        onProgress(progress)
                        val quartile = progress.percent / 25
                        if (quartile > lastCallbackQuartile && quartile in 1..3) {
                            lastCallbackQuartile = quartile
                            callbackEmitter(
                                "app:distro-progress",
                                "${spec.id}: ${progress.percent}% ($bytesRead/$totalBytes bytes)"
                            )
                        }
                    }
                }
            }

            if (bytesRead != lastReportedBytes) {
                onProgress(
                    DistroInstallProgress(
                        distroId = spec.id,
                        stage = DistroInstallStage.DOWNLOADING,
                        bytesRead = bytesRead,
                        totalBytes = maxOf(totalBytes, bytesRead),
                        message = "Downloaded"
                    )
                )
            }

            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.VERIFYING,
                    bytesRead = bytesRead,
                    totalBytes = maxOf(totalBytes, bytesRead),
                    message = "Verifying SHA-256..."
                )
            )
            val actualHash = digest.digest().joinToString("") { "%02x".format(it) }
            if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                tempFile.delete()
                throw SecurityException(
                    "Distro SHA-256 mismatch for ${spec.id}: expected=$expectedHash, actual=$actualHash"
                )
            }

            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.FINALIZING,
                    bytesRead = bytesRead,
                    totalBytes = maxOf(totalBytes, bytesRead),
                    message = "Finalizing image..."
                )
            )
            if (finalFile.exists()) finalFile.delete()
            check(tempFile.renameTo(finalFile)) { "Failed to finalize distro image $fileName" }

            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.DONE,
                    bytesRead = bytesRead,
                    totalBytes = maxOf(totalBytes, bytesRead),
                    message = "Installed & verified"
                )
            )
            callbackEmitter(
                "desktop:distro-verified",
                "Verified distro '${spec.displayName}' (${finalFile.length()} bytes, SHA-256 ok)"
            )
            return finalFile
        } catch (t: Throwable) {
            if (tempFile.exists()) tempFile.delete()
            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.ERROR,
                    bytesRead = bytesRead,
                    totalBytes = totalBytes,
                    message = t.message ?: "Install failed"
                )
            )
            throw t
        }
    }

    fun download(
        spec: DistroSpec,
        onProgress: (DistroInstallProgress) -> Unit = {}
    ): File {
        cachedFile(spec)?.let { existing ->
            onProgress(
                DistroInstallProgress(
                    distroId = spec.id,
                    stage = DistroInstallStage.DONE,
                    bytesRead = existing.length(),
                    totalBytes = existing.length(),
                    message = "Cached"
                )
            )
            return existing
        }
        val url = requireNotNull(spec.downloadUrl) { "No download URL for ${spec.id}" }
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = true
            connectTimeout = 15000
            readTimeout = 60000
        }
        return try {
            require(conn.responseCode in 200..299) {
                "HTTP ${conn.responseCode} downloading ${spec.id}"
            }
            val contentLength = conn.contentLengthLong.takeIf { it > 0L } ?: spec.sizeBytes
            conn.inputStream.use { stream ->
                installFromStream(spec, stream, totalBytesOverride = contentLength, onProgress = onProgress)
            }
        } finally {
            conn.disconnect()
        }
    }

    fun installAllSequential(
        specs: List<DistroSpec> = DistroCatalog.ALL.filter { it.fileName != null },
        downloader: (DistroSpec, (DistroInstallProgress) -> Unit) -> File = { s, cb -> download(s, cb) },
        onDistroProgress: (DistroInstallProgress) -> Unit = {},
        onQueueProgress: (currentIndex: Int, totalCount: Int, currentSpec: DistroSpec) -> Unit = { _, _, _ -> }
    ): List<File> {
        val downloadable = specs.filter { it.fileName != null }
        callbackEmitter(
            "app:distro-queue-start",
            "Sequential install started for ${downloadable.size} distros: ${downloadable.joinToString(",") { it.id }}"
        )
        val installed = mutableListOf<File>()
        downloadable.forEachIndexed { idx, spec ->
            onQueueProgress(idx + 1, downloadable.size, spec)
            val file = downloader(spec, onDistroProgress)
            installed.add(file)
        }
        callbackEmitter(
            "app:distro-queue-done",
            "Sequential install completed (${installed.size}/${downloadable.size} distros verified)"
        )
        return installed
    }
}
