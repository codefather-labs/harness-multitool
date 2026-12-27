package dev.ultimatool.android.linux

import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream
import java.io.RandomAccessFile

data class RangeSliceResponse(
    val statusCode: Int,
    val reasonPhrase: String,
    val mimeType: String,
    val headers: Map<String, String>,
    val body: InputStream
)

class DistroRangeAssetHandler(
    private val distrosDir: File
) {
    fun handle(fileName: String, method: String, rangeHeader: String?): RangeSliceResponse? {
        if (fileName.isBlank() || fileName.contains('/') || fileName.contains('\\') || fileName.contains("..")) {
            return null
        }
        val file = File(distrosDir, fileName)
        if (!file.exists() || !file.isFile) return null

        val fileLength = file.length()
        val etag = "\"${file.length()}-${file.lastModified()}\""
        val baseHeaders = mutableMapOf(
            "Accept-Ranges" to "bytes",
            "ETag" to etag,
            "Access-Control-Allow-Origin" to "*",
            "Access-Control-Expose-Headers" to "Content-Length, Content-Range, Accept-Ranges, ETag"
        )

        if (method.equals("HEAD", ignoreCase = true)) {
            baseHeaders["Content-Length"] = fileLength.toString()
            return RangeSliceResponse(
                statusCode = 200,
                reasonPhrase = "OK",
                mimeType = "application/octet-stream",
                headers = baseHeaders,
                body = ByteArrayInputStream(ByteArray(0))
            )
        }

        if (rangeHeader != null && rangeHeader.startsWith("bytes=")) {
            val spec = rangeHeader.removePrefix("bytes=").substringBefore(',').trim()
            val dash = spec.indexOf('-')
            if (dash >= 0) {
                val startStr = spec.substring(0, dash).trim()
                val endStr = spec.substring(dash + 1).trim()
                val start = startStr.toLongOrNull() ?: 0L
                val end = (endStr.toLongOrNull() ?: (fileLength - 1)).coerceAtMost(fileLength - 1)
                if (start < 0 || start >= fileLength || end < start) {
                    baseHeaders["Content-Range"] = "bytes */$fileLength"
                    return RangeSliceResponse(
                        statusCode = 416,
                        reasonPhrase = "Range Not Satisfiable",
                        mimeType = "application/octet-stream",
                        headers = baseHeaders,
                        body = ByteArrayInputStream(ByteArray(0))
                    )
                }
                val sliceLen = end - start + 1
                baseHeaders["Content-Range"] = "bytes $start-$end/$fileLength"
                baseHeaders["Content-Length"] = sliceLen.toString()
                return RangeSliceResponse(
                    statusCode = 206,
                    reasonPhrase = "Partial Content",
                    mimeType = "application/octet-stream",
                    headers = baseHeaders,
                    body = BoundedRandomAccessInputStream(file, start, sliceLen)
                )
            }
        }

        baseHeaders["Content-Length"] = fileLength.toString()
        return RangeSliceResponse(
            statusCode = 200,
            reasonPhrase = "OK",
            mimeType = "application/octet-stream",
            headers = baseHeaders,
            body = BoundedRandomAccessInputStream(file, 0L, fileLength)
        )
    }
}

private class BoundedRandomAccessInputStream(
    file: File,
    offset: Long,
    length: Long
) : InputStream() {
    private val raf = RandomAccessFile(file, "r").apply { seek(offset) }
    private var remaining = length

    override fun read(): Int {
        if (remaining <= 0) return -1
        val b = raf.read()
        if (b >= 0) remaining--
        return b
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (remaining <= 0) return -1
        val toRead = minOf(len.toLong(), remaining).toInt()
        val n = raf.read(b, off, toRead)
        if (n > 0) remaining -= n
        return n
    }

    override fun close() {
        raf.close()
    }
}
