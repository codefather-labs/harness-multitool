package dev.ultimatool.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountTree
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.MapPreviewNode

private val GraphCyan = Color(0xFF06B6D4)
private val GraphViolet = Color(0xFFA855F7)

data class MermaidEdge(
    val fromId: String,
    val toId: String,
    val label: String = ""
)

data class MermaidGraphModel(
    val nodes: List<MapPreviewNode>,
    val edges: List<MermaidEdge>
)

private val MERMAID_EDGE_REGEX = Regex(
    """^\s*([A-Za-z0-9_]+)(?:\s*[\[\(\{]+([^\]\)\}]+)[\]\)\}]+)?\s*(?:-->|==>|-.->|->)\s*(?:\|([^|]+)\|\s*)?([A-Za-z0-9_]+)(?:\s*[\[\(\{]+([^\]\)\}]+)[\]\)\}]+)?"""
)

fun parseMermaidGraph(source: String): MermaidGraphModel {
    val labelById = linkedMapOf<String, String>()
    val edges = mutableListOf<MermaidEdge>()
    for (rawLine in source.lines()) {
        val line = rawLine.trim()
        if (line.isEmpty() || line.startsWith("%%") ||
            line.startsWith("flowchart", ignoreCase = true) ||
            line.startsWith("graph", ignoreCase = true) ||
            line.startsWith("subgraph", ignoreCase = true) ||
            line.equals("end", ignoreCase = true)
        ) continue
        val m = MERMAID_EDGE_REGEX.find(line) ?: continue
        val fromId = m.groupValues[1]
        val fromLabel = m.groupValues[2].trim().trim('"')
        val edgeLabel = m.groupValues[3].trim()
        val toId = m.groupValues[4]
        val toLabel = m.groupValues[5].trim().trim('"')
        if (fromId !in labelById || fromLabel.isNotEmpty()) {
            labelById[fromId] = fromLabel.ifEmpty { labelById[fromId] ?: fromId }
        }
        if (toId !in labelById || toLabel.isNotEmpty()) {
            labelById[toId] = toLabel.ifEmpty { labelById[toId] ?: toId }
        }
        edges.add(MermaidEdge(fromId, toId, edgeLabel))
    }
    val nodes = labelById.entries.mapIndexed { idx, (id, label) ->
        val kind = when {
            idx == 0 || label.equals("start", ignoreCase = true) -> "start"
            idx == labelById.size - 1 && (label.equals("end", ignoreCase = true) || label.equals("done", ignoreCase = true)) -> "end"
            else -> "process"
        }
        MapPreviewNode(
            id = (idx + 1).toLong(),
            kind = kind,
            text = label.ifBlank { id },
            state = if (idx == 0) "done" else "open"
        )
    }
    return MermaidGraphModel(nodes = nodes, edges = edges)
}

/**
 * Rich visual Flowchart canvas (faithful Jetpack Compose port of Desktop `FlowchartMiniSvg`):
 * rounded start/end terminals, status-colored nodes, directional arrows with filled arrowheads,
 * and smooth horizontal scroll.
 */
@Composable
fun VisualFlowchartCanvas(
    nodes: List<MapPreviewNode>,
    edgeLabels: List<String> = emptyList(),
    onNodeTap: ((MapPreviewNode) -> Unit)? = null
) {
    val visible = remember(nodes) { nodes.filter { it.kind != "topic" } }
    if (visible.isEmpty()) {
        Text(
            text = "No flowchart steps yet.",
            fontSize = 12.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(8.dp)
        )
        return
    }

    val nodeW = 136.dp
    val nodeH = 44.dp
    val gap = 36.dp
    val padX = 14.dp
    val totalW = padX * 2 + nodeW * visible.size + gap * (visible.size - 1).coerceAtLeast(0)
    val totalH = 92.dp
    val density = LocalDensity.current
    val arrowColor = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f)
    val activeIdx = visible.indexOfFirst { it.active || (it.state != "done" && it.kind != "start" && it.kind != "end") }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
    ) {
        Box(
            modifier = Modifier
                .width(totalW)
                .height(totalH)
        ) {
            // Draw directional connector arrows with filled arrowheads on Canvas
            Canvas(modifier = Modifier.fillMaxSize()) {
                val nodeWPx = with(density) { nodeW.toPx() }
                val gapPx = with(density) { gap.toPx() }
                val padXPx = with(density) { padX.toPx() }
                val cy = size.height / 2f
                val headSize = with(density) { 6.dp.toPx() }

                for (idx in 0 until visible.lastIndex) {
                    val startX = padXPx + idx * (nodeWPx + gapPx) + nodeWPx + 2f
                    val endX = padXPx + (idx + 1) * (nodeWPx + gapPx) - 3f
                    drawLine(
                        color = arrowColor,
                        start = Offset(startX, cy),
                        end = Offset(endX - headSize * 0.7f, cy),
                        strokeWidth = with(density) { 1.6.dp.toPx() },
                        cap = StrokeCap.Round
                    )
                    val head = Path().apply {
                        moveTo(endX, cy)
                        lineTo(endX - headSize, cy - headSize * 0.65f)
                        lineTo(endX - headSize, cy + headSize * 0.65f)
                        close()
                    }
                    drawPath(path = head, color = arrowColor)
                }
            }

            // Place interactive styled nodes over the connector canvas
            visible.forEachIndexed { idx, node ->
                val x = padX + (nodeW + gap) * idx
                val y = (totalH - nodeH) / 2
                val isTerminal = node.kind == "start" || node.kind == "end"
                val isDone = node.state == "done"
                val isDropped = node.state == "dropped"
                val isActive = !isDone && !isDropped && !isTerminal && idx == activeIdx
                val stroke = when {
                    isDone -> UltimatoolColors.EmeraldOk
                    isDropped -> UltimatoolColors.RoseError
                    isActive -> UltimatoolColors.IndigoAccent
                    else -> MaterialTheme.colorScheme.outline
                }
                val fill = when {
                    isDone -> UltimatoolColors.EmeraldOk.copy(alpha = 0.14f)
                    isDropped -> UltimatoolColors.RoseError.copy(alpha = 0.12f)
                    isActive -> UltimatoolColors.IndigoAccent.copy(alpha = 0.16f)
                    else -> MaterialTheme.colorScheme.surface
                }
                val shape = RoundedCornerShape(if (isTerminal) 22.dp else 10.dp)

                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier
                        .offset(x = x, y = y)
                        .width(nodeW)
                        .height(nodeH)
                        .clip(shape)
                        .background(fill)
                        .border(1.3.dp, stroke, shape)
                        .then(if (onNodeTap != null) Modifier.clickable { onNodeTap(node) } else Modifier)
                        .padding(horizontal = 10.dp)
                ) {
                    if (!isTerminal) {
                        if (isDone) {
                            Icon(
                                Icons.Default.Check,
                                contentDescription = null,
                                tint = UltimatoolColors.EmeraldOk,
                                modifier = Modifier.size(13.dp)
                            )
                        } else {
                            Box(
                                modifier = Modifier
                                    .size(7.dp)
                                    .clip(CircleShape)
                                    .background(if (isActive) UltimatoolColors.IndigoSoft else MaterialTheme.colorScheme.onSurfaceVariant)
                            )
                        }
                    }
                    Text(
                        text = node.text,
                        fontSize = 11.5.sp,
                        fontWeight = if (isTerminal || isActive) FontWeight.SemiBold else FontWeight.Medium,
                        color = MaterialTheme.colorScheme.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                }

                // Optional edge label above arrow
                val edgeLabel = edgeLabels.getOrNull(idx).orEmpty()
                if (edgeLabel.isNotBlank() && idx < visible.lastIndex) {
                    Text(
                        text = edgeLabel.take(10),
                        fontSize = 9.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.offset(x = x + nodeW + 4.dp, y = y - 12.dp)
                    )
                }
            }
        }
    }
}

/**
 * Rich visual Mind Map canvas (faithful Jetpack Compose port of Desktop `MindMapMiniSvg`):
 * central indigo root node with smooth cubic Bezier curves fanning out to left & right child branches
 * and color-coded kind tags (`decision`, `task`, `goal`, `dead-end`, `fact`).
 */
@Composable
fun VisualMindMapCanvas(
    title: String,
    nodes: List<MapPreviewNode>,
    rootId: Long? = null
) {
    val rootNode = nodes.firstOrNull { rootId != null && it.id == rootId } ?: nodes.firstOrNull()
    val children = remember(nodes, rootNode) {
        if (rootNode == null) emptyList()
        else nodes.filter { it.id != rootNode.id }.take(8)
    }
    val leftNodes = children.filterIndexed { i, _ -> i % 2 == 0 }
    val rightNodes = children.filterIndexed { i, _ -> i % 2 == 1 }

    val canvasW = 540.dp
    val rows = maxOf(2, leftNodes.size, rightNodes.size)
    val canvasH = (rows * 48 + 28).dp
    val rootW = 148.dp
    val rootH = 42.dp
    val childW = 154.dp
    val childH = 36.dp
    val padX = 14.dp
    val density = LocalDensity.current
    val edgeColor = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.55f)

    fun branchY(idx: Int, count: Int, totalH: Float): Float {
        if (count <= 1) return totalH / 2f
        val top = with(density) { 28.dp.toPx() }
        val bottom = totalH - top
        return top + (idx.toFloat() / (count - 1).coerceAtLeast(1)) * (bottom - top)
    }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
    ) {
        Box(
            modifier = Modifier
                .width(canvasW)
                .height(canvasH)
        ) {
            // Smooth cubic Bezier branches from central root to left & right child nodes
            Canvas(modifier = Modifier.fillMaxSize()) {
                val cx = size.width / 2f
                val cy = size.height / 2f
                val halfRootW = with(density) { (rootW / 2).toPx() }
                val padXPx = with(density) { padX.toPx() }
                val childWPx = with(density) { childW.toPx() }
                val stroke = Stroke(width = with(density) { 1.4.dp.toPx() }, cap = StrokeCap.Round)

                leftNodes.forEachIndexed { idx, _ ->
                    val ny = branchY(idx, leftNodes.size, size.height)
                    val sx = cx - halfRootW
                    val ex = padXPx + childWPx
                    val mx = (sx + ex) / 2f
                    val path = Path().apply {
                        moveTo(sx, cy)
                        cubicTo(mx, cy, mx, ny, ex, ny)
                    }
                    drawPath(path = path, color = edgeColor, style = stroke)
                }
                rightNodes.forEachIndexed { idx, _ ->
                    val ny = branchY(idx, rightNodes.size, size.height)
                    val sx = cx + halfRootW
                    val ex = size.width - padXPx - childWPx
                    val mx = (sx + ex) / 2f
                    val path = Path().apply {
                        moveTo(sx, cy)
                        cubicTo(mx, cy, mx, ny, ex, ny)
                    }
                    drawPath(path = path, color = edgeColor, style = stroke)
                }
            }

            // Left child branch cards
            leftNodes.forEachIndexed { idx, node ->
                val nyDp = with(density) { branchY(idx, leftNodes.size, with(density) { canvasH.toPx() }).toDp() }
                MindMapBranchPill(
                    node = node,
                    modifier = Modifier
                        .offset(x = padX, y = nyDp - childH / 2)
                        .width(childW)
                        .height(childH)
                )
            }

            // Right child branch cards
            rightNodes.forEachIndexed { idx, node ->
                val nyDp = with(density) { branchY(idx, rightNodes.size, with(density) { canvasH.toPx() }).toDp() }
                MindMapBranchPill(
                    node = node,
                    modifier = Modifier
                        .offset(x = canvasW - padX - childW, y = nyDp - childH / 2)
                        .width(childW)
                        .height(childH)
                )
            }

            // Central root node
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                modifier = Modifier
                    .offset(x = (canvasW - rootW) / 2, y = (canvasH - rootH) / 2)
                    .width(rootW)
                    .height(rootH)
                    .clip(RoundedCornerShape(11.dp))
                    .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.22f))
                    .border(1.5.dp, UltimatoolColors.IndigoAccent, RoundedCornerShape(11.dp))
                    .padding(horizontal = 10.dp)
            ) {
                Box(
                    modifier = Modifier
                        .size(7.dp)
                        .clip(CircleShape)
                        .background(UltimatoolColors.IndigoSoft)
                )
                Text(
                    text = rootNode?.text?.ifBlank { title } ?: title,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Bold,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun MindMapBranchPill(
    node: MapPreviewNode,
    modifier: Modifier
) {
    val kindColor = when (node.kind.lowercase()) {
        "decision" -> UltimatoolColors.EmeraldOk
        "task", "goal" -> UltimatoolColors.IndigoSoft
        "dead-end", "problem" -> UltimatoolColors.RoseError
        "question" -> Color(0xFFF59E0B)
        else -> GraphCyan
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surface)
            .border(1.dp, kindColor.copy(alpha = 0.55f), RoundedCornerShape(8.dp))
            .padding(horizontal = 9.dp)
    ) {
        Text(
            text = node.text,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        Text(
            text = node.kind.take(8),
            fontSize = 9.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.SemiBold,
            color = kindColor,
            maxLines = 1
        )
    }
}

/**
 * Renders a ```mermaid fenced block inside chat messages as an interactive visual Flowchart Canvas
 * with a Diagram / Source toggle.
 */
@Composable
fun MermaidVisualCard(
    source: String,
    onCopy: (String) -> Unit
) {
    val parsed = remember(source) { parseMermaidGraph(source) }
    var showSource by remember(source) { mutableStateOf(parsed.nodes.isEmpty()) }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(
                    Icons.Default.AccountTree,
                    contentDescription = null,
                    tint = UltimatoolColors.EmeraldOk,
                    modifier = Modifier.size(14.dp)
                )
                Text(
                    text = "Mermaid Diagram",
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold
                )
            }
            if (parsed.nodes.isNotEmpty()) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .clickable { showSource = !showSource }
                        .padding(horizontal = 7.dp, vertical = 3.dp)
                ) {
                    Icon(
                        if (showSource) Icons.Default.Hub else Icons.Default.Code,
                        contentDescription = null,
                        tint = UltimatoolColors.IndigoSoft,
                        modifier = Modifier.size(12.dp)
                    )
                    Text(
                        text = if (showSource) "Diagram" else "Source",
                        fontSize = 10.5.sp,
                        color = UltimatoolColors.IndigoSoft
                    )
                }
            }
        }
        if (showSource || parsed.nodes.isEmpty()) {
            Box(modifier = Modifier.padding(8.dp)) {
                MarkdownCodeBlock(language = "mermaid", code = source, onCopy = onCopy)
            }
        } else {
            VisualFlowchartCanvas(
                nodes = parsed.nodes,
                edgeLabels = parsed.edges.map { it.label }
            )
        }
    }
}
