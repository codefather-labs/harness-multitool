package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

sealed class MarkdownBlock {
    data class Heading(val level: Int, val text: String) : MarkdownBlock()
    data class Paragraph(val text: String) : MarkdownBlock()
    data class BulletItem(val indent: Int, val text: String) : MarkdownBlock()
    data class OrderedItem(val indent: Int, val number: String, val text: String) : MarkdownBlock()
    data class BlockQuote(val text: String) : MarkdownBlock()
    data class CodeBlock(val language: String, val code: String) : MarkdownBlock()
    data class MermaidBlock(val source: String) : MarkdownBlock()
    data class Table(val headers: List<String>, val rows: List<List<String>>) : MarkdownBlock()
    data object HorizontalRule : MarkdownBlock()
}

private val HEADING_REGEX = Regex("^(#{1,4})\\s+(.+)$")
private val BULLET_REGEX = Regex("^(\\s*)[-*+]\\s+(.+)$")
private val ORDERED_REGEX = Regex("^(\\s*)(\\d+\\.)\\s+(.+)$")
private val HR_REGEX = Regex("^\\s*([-*_]){3,}\\s*$")
private val TABLE_SEP_REGEX = Regex("^\\s*\\|?[\\s:|-]+\\|?\\s*$")

fun parseMarkdownBlocks(raw: String): List<MarkdownBlock> {
    val lines = raw.replace("\r\n", "\n").split("\n")
    val out = mutableListOf<MarkdownBlock>()
    var i = 0

    while (i < lines.size) {
        val line = lines[i]
        val trimmed = line.trim()

        if (trimmed.isEmpty()) {
            i++
            continue
        }

        // Fenced code block (```lang ... ```)
        if (trimmed.startsWith("```")) {
            val lang = trimmed.removePrefix("```").trim().lowercase()
            val codeLines = mutableListOf<String>()
            i++
            while (i < lines.size && !lines[i].trim().startsWith("```")) {
                codeLines.add(lines[i])
                i++
            }
            if (i < lines.size) i++ // consume closing ```
            val code = codeLines.joinToString("\n").trimEnd()
            if (lang == "mermaid") {
                out.add(MarkdownBlock.MermaidBlock(code))
            } else {
                out.add(MarkdownBlock.CodeBlock(lang.ifBlank { "code" }, code))
            }
            continue
        }

        // Horizontal rule
        if (HR_REGEX.matches(trimmed) && !trimmed.contains("|")) {
            out.add(MarkdownBlock.HorizontalRule)
            i++
            continue
        }

        // Heading (# .. ####)
        HEADING_REGEX.matchEntire(trimmed)?.let { m ->
            out.add(MarkdownBlock.Heading(m.groupValues[1].length, m.groupValues[2].trim()))
            i++
            continue
        }

        // GFM Table (header | next line separator)
        if (trimmed.contains("|") && i + 1 < lines.size && isTableSeparator(lines[i + 1])) {
            val headers = splitTableRow(trimmed)
            i += 2
            val rows = mutableListOf<List<String>>()
            while (i < lines.size && lines[i].trim().contains("|") && lines[i].trim().isNotEmpty()) {
                rows.add(splitTableRow(lines[i].trim()))
                i++
            }
            if (headers.isNotEmpty()) {
                out.add(MarkdownBlock.Table(headers, rows))
                continue
            }
        }

        // Blockquote (> ...)
        if (trimmed.startsWith(">")) {
            val quoteLines = mutableListOf<String>()
            while (i < lines.size && lines[i].trim().startsWith(">")) {
                quoteLines.add(lines[i].trim().removePrefix(">").trimStart())
                i++
            }
            out.add(MarkdownBlock.BlockQuote(quoteLines.joinToString("\n")))
            continue
        }

        // Bullet list item
        BULLET_REGEX.matchEntire(line)?.let { m ->
            val indent = (m.groupValues[1].length / 2).coerceAtMost(3)
            out.add(MarkdownBlock.BulletItem(indent, m.groupValues[2].trim()))
            i++
            continue
        }

        // Ordered list item
        ORDERED_REGEX.matchEntire(line)?.let { m ->
            val indent = (m.groupValues[1].length / 2).coerceAtMost(3)
            out.add(MarkdownBlock.OrderedItem(indent, m.groupValues[2], m.groupValues[3].trim()))
            i++
            continue
        }

        // Paragraph (accumulate consecutive plain lines)
        val paraLines = mutableListOf(trimmed)
        i++
        while (i < lines.size) {
            val next = lines[i]
            val nt = next.trim()
            if (nt.isEmpty() ||
                nt.startsWith("```") ||
                nt.startsWith(">") ||
                HEADING_REGEX.matches(nt) ||
                BULLET_REGEX.matches(next) ||
                ORDERED_REGEX.matches(next) ||
                HR_REGEX.matches(nt) ||
                (nt.contains("|") && i + 1 < lines.size && isTableSeparator(lines[i + 1]))
            ) {
                break
            }
            paraLines.add(nt)
            i++
        }
        out.add(MarkdownBlock.Paragraph(paraLines.joinToString(" ")))
    }
    return out
}

private fun isTableSeparator(line: String): Boolean {
    val t = line.trim()
    return t.contains("-") && t.contains("|") && TABLE_SEP_REGEX.matches(t)
}

private fun splitTableRow(line: String): List<String> =
    line.trim().removePrefix("|").removeSuffix("|").split("|").map { it.trim() }

private val INLINE_TOKEN_REGEX = Regex(
    """(`[^`]+`|\*\*\*[^*]+\*\*\*|\*\*[^*]+\*\*|__[^_]+__|~~[^~]+~~|\*[^*\n]+\*|\[[^\]]+\]\([^)]+\))"""
)

fun buildInlineMarkdownAnnotatedString(
    text: String,
    codeBg: Color,
    codeFg: Color,
    linkColor: Color
): AnnotatedString = buildAnnotatedString {
    var cursor = 0
    for (m in INLINE_TOKEN_REGEX.findAll(text)) {
        if (m.range.first > cursor) {
            append(text.substring(cursor, m.range.first))
        }
        val token = m.value
        when {
            token.startsWith("`") && token.endsWith("`") -> {
                val inner = token.substring(1, token.length - 1)
                pushStyle(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 12.5.sp,
                        background = codeBg,
                        color = codeFg
                    )
                )
                append(" $inner ")
                pop()
            }
            token.startsWith("***") && token.endsWith("***") -> {
                pushStyle(SpanStyle(fontWeight = FontWeight.Bold, fontStyle = FontStyle.Italic))
                append(token.substring(3, token.length - 3))
                pop()
            }
            (token.startsWith("**") && token.endsWith("**")) || (token.startsWith("__") && token.endsWith("__")) -> {
                pushStyle(SpanStyle(fontWeight = FontWeight.Bold))
                append(token.substring(2, token.length - 2))
                pop()
            }
            token.startsWith("~~") && token.endsWith("~~") -> {
                pushStyle(SpanStyle(textDecoration = TextDecoration.LineThrough))
                append(token.substring(2, token.length - 2))
                pop()
            }
            token.startsWith("*") && token.endsWith("*") -> {
                pushStyle(SpanStyle(fontStyle = FontStyle.Italic))
                append(token.substring(1, token.length - 1))
                pop()
            }
            token.startsWith("[") && token.contains("](") -> {
                val closeIdx = token.indexOf("](")
                val label = token.substring(1, closeIdx)
                val url = token.substring(closeIdx + 2, token.length - 1)
                val isFile = url.startsWith("file://")
                pushStyle(
                    SpanStyle(
                        color = if (isFile) codeFg else linkColor,
                        fontFamily = if (isFile) FontFamily.Monospace else null,
                        background = if (isFile) codeBg else Color.Unspecified,
                        textDecoration = if (isFile) null else TextDecoration.Underline,
                        fontWeight = FontWeight.Medium
                    )
                )
                append(if (isFile) " $label " else label)
                pop()
            }
            else -> append(token)
        }
        cursor = m.range.last + 1
    }
    if (cursor < text.length) {
        append(text.substring(cursor))
    }
}

@Composable
fun MarkdownMessage(
    content: String,
    isError: Boolean = false,
    onCopyCode: (String) -> Unit = {},
    mermaidRenderer: (@Composable (String) -> Unit)? = null
) {
    val blocks = remember(content) { parseMarkdownBlocks(content) }
    val baseColor = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
    val codeBg = MaterialTheme.colorScheme.surface
    val codeFg = UltimatoolColors.IndigoSoft
    val linkColor = Color(0xFF60A5FA)

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(7.dp)
    ) {
        blocks.forEach { block ->
            when (block) {
                is MarkdownBlock.Heading -> {
                    val fontSize = when (block.level) {
                        1 -> 18.sp
                        2 -> 16.5.sp
                        3 -> 15.sp
                        else -> 14.sp
                    }
                    Text(
                        text = buildInlineMarkdownAnnotatedString(block.text, codeBg, codeFg, linkColor),
                        fontSize = fontSize,
                        lineHeight = fontSize * 1.35f,
                        fontWeight = FontWeight.Bold,
                        color = baseColor,
                        modifier = Modifier.padding(top = if (block.level <= 2) 6.dp else 3.dp)
                    )
                }
                is MarkdownBlock.Paragraph -> {
                    Text(
                        text = buildInlineMarkdownAnnotatedString(block.text, codeBg, codeFg, linkColor),
                        fontSize = 14.sp,
                        lineHeight = 20.5.sp,
                        color = baseColor
                    )
                }
                is MarkdownBlock.BulletItem -> {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(start = (block.indent * 14).dp),
                        horizontalArrangement = Arrangement.spacedBy(7.dp)
                    ) {
                        Text(
                            text = if (block.indent == 0) "•" else "◦",
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Bold,
                            color = UltimatoolColors.IndigoSoft
                        )
                        Text(
                            text = buildInlineMarkdownAnnotatedString(block.text, codeBg, codeFg, linkColor),
                            fontSize = 14.sp,
                            lineHeight = 20.sp,
                            color = baseColor,
                            modifier = Modifier.weight(1f)
                        )
                    }
                }
                is MarkdownBlock.OrderedItem -> {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(start = (block.indent * 14).dp),
                        horizontalArrangement = Arrangement.spacedBy(7.dp)
                    ) {
                        Text(
                            text = block.number,
                            fontSize = 13.5.sp,
                            fontFamily = FontFamily.Monospace,
                            fontWeight = FontWeight.SemiBold,
                            color = UltimatoolColors.IndigoSoft
                        )
                        Text(
                            text = buildInlineMarkdownAnnotatedString(block.text, codeBg, codeFg, linkColor),
                            fontSize = 14.sp,
                            lineHeight = 20.sp,
                            color = baseColor,
                            modifier = Modifier.weight(1f)
                        )
                    }
                }
                is MarkdownBlock.BlockQuote -> {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.08f))
                            .border(0.5.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.3f), RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .width(3.dp)
                                .height(20.dp)
                                .clip(RoundedCornerShape(2.dp))
                                .background(UltimatoolColors.IndigoAccent)
                        )
                        Text(
                            text = buildInlineMarkdownAnnotatedString(block.text, codeBg, codeFg, linkColor),
                            fontSize = 13.5.sp,
                            lineHeight = 19.sp,
                            fontStyle = FontStyle.Italic,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.weight(1f)
                        )
                    }
                }
                is MarkdownBlock.HorizontalRule -> {
                    HorizontalDivider(
                        color = MaterialTheme.colorScheme.outline,
                        modifier = Modifier.padding(vertical = 4.dp)
                    )
                }
                is MarkdownBlock.CodeBlock -> {
                    MarkdownCodeBlock(
                        language = block.language,
                        code = block.code,
                        onCopy = onCopyCode
                    )
                }
                is MarkdownBlock.MermaidBlock -> {
                    if (mermaidRenderer != null) {
                        mermaidRenderer(block.source)
                    } else {
                        MarkdownCodeBlock(
                            language = "mermaid",
                            code = block.source,
                            onCopy = onCopyCode
                        )
                    }
                }
                is MarkdownBlock.Table -> {
                    MarkdownTableCard(
                        headers = block.headers,
                        rows = block.rows,
                        codeBg = codeBg,
                        codeFg = codeFg,
                        linkColor = linkColor
                    )
                }
            }
        }
    }
}

@Composable
fun MarkdownCodeBlock(
    language: String,
    code: String,
    onCopy: (String) -> Unit
) {
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1500)
            copied = false
        }
    }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = language,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                modifier = Modifier.clickable {
                    onCopy(code)
                    copied = true
                }
            ) {
                Icon(
                    if (copied) Icons.Default.Check else Icons.Default.ContentCopy,
                    contentDescription = "Copy",
                    tint = if (copied) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(13.dp)
                )
                Text(
                    text = if (copied) "Copied" else "Copy",
                    fontSize = 11.sp,
                    color = if (copied) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(10.dp)
        ) {
            Text(
                text = code,
                fontSize = 12.sp,
                lineHeight = 17.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurface
            )
        }
    }
}

@Composable
private fun MarkdownTableCard(
    headers: List<String>,
    rows: List<List<String>>,
    codeBg: Color,
    codeFg: Color,
    linkColor: Color
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surface)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
            .horizontalScroll(rememberScrollState())
    ) {
        Row(
            modifier = Modifier
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .padding(horizontal = 10.dp, vertical = 7.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            headers.forEach { h ->
                Text(
                    text = buildInlineMarkdownAnnotatedString(h, codeBg, codeFg, linkColor),
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.widthIn(min = 84.dp, max = 180.dp)
                )
            }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        rows.forEachIndexed { rIdx, row ->
            Row(
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                headers.indices.forEach { cIdx ->
                    val cell = row.getOrElse(cIdx) { "" }
                    Text(
                        text = buildInlineMarkdownAnnotatedString(cell, codeBg, codeFg, linkColor),
                        fontSize = 12.sp,
                        lineHeight = 16.sp,
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.widthIn(min = 84.dp, max = 180.dp)
                    )
                }
            }
            if (rIdx < rows.lastIndex) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
            }
        }
    }
}
