package dev.ultimatool.android.ui

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.AccountTree
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.CheckBox
import androidx.compose.material.icons.filled.CheckBoxOutlineBlank
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.Compress
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.DataObject
import androidx.compose.material.icons.filled.DesktopWindows
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Psychology
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.SmartToy
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.MapPreviewData
import dev.ultimatool.android.agent.RustPendingAsk
import dev.ultimatool.android.agent.UiChatMessage
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val AmberAccent = Color(0xFFF59E0B)
private val CyanAccent = Color(0xFF06B6D4)
private val BlueAccent = Color(0xFF3B82F6)
private val VioletAccent = Color(0xFFA855F7)

data class SlashCommandItem(
    val cmd: String,
    val usage: String,
    val description: String
)

val ANDROID_SLASH_COMMANDS: List<SlashCommandItem> = listOf(
    SlashCommandItem("/plan", "/plan [off]", "Toggle Planning Pipeline mode"),
    SlashCommandItem("/stepdebug", "/stepdebug [off]", "Toggle step-debug mode"),
    SlashCommandItem("/protocol", "/protocol <name|off>", "Propose or stop a behavioral protocol"),
    SlashCommandItem("/protocols", "/protocols", "List available protocols"),
    SlashCommandItem("/skills", "/skills", "List harness skills"),
    SlashCommandItem("/monitors", "/monitors", "List active daemon monitors"),
    SlashCommandItem("/nick", "/nick <name>", "Set session display name"),
    SlashCommandItem("/clear", "/clear", "Clear visible chat transcript"),
    SlashCommandItem("/workspace", "/workspace", "Open Project Workspace (Journal & Maps)"),
    SlashCommandItem("/settings", "/settings", "Open Settings Control Center")
)

private fun pickToolIcon(name: String): Pair<ImageVector, Color> {
    val n = name.lowercase()
    return when {
        n.contains("command") || n.contains("shell") || n.contains("bash") ->
            Icons.Default.Terminal to AmberAccent
        n.contains("read") || n.contains("edit") || n.contains("write") || n.contains("file") ->
            Icons.Default.Code to CyanAccent
        n.contains("search") || n.contains("grep") || n.contains("journal") ->
            Icons.Default.Search to CyanAccent
        n.contains("chrome") || n.contains("web") || n.contains("fetch") ->
            Icons.Default.Language to BlueAccent
        n.contains("computer_") ->
            Icons.Default.DesktopWindows to UltimatoolColors.IndigoSoft
        n.contains("flowchart") ->
            Icons.Default.AccountTree to UltimatoolColors.EmeraldOk
        n.contains("mindmap") || n.contains("map_") ->
            Icons.Default.Hub to VioletAccent
        else ->
            Icons.Default.Build to AmberAccent
    }
}

private fun formatShortTime(tsMs: Long): String = try {
    SimpleDateFormat("HH:mm", Locale.US).format(Date(tsMs))
} catch (_: Throwable) {
    ""
}

/**
 * Port of Desktop Ultimatool `ChatCards.tsx` -> `ToolCallCard` + `InlineMapCard`.
 */
@Composable
fun DesktopToolCallCard(
    msg: UiChatMessage,
    mapPreview: MapPreviewData? = null,
    onCopyText: (String) -> Unit,
    onOpenWorkspace: () -> Unit
) {
    var open by remember(msg.id) { mutableStateOf(msg.toolStatus == "error" || msg.toolStatus == "denied") }
    val status = msg.toolStatus.ifBlank { if (msg.isError) "error" else "done" }
    val toolName = msg.toolName ?: msg.meta ?: "tool"
    val hasDetails = !msg.toolInput.isNullOrBlank() || !msg.toolOutput.isNullOrBlank() || !msg.decidedBy.isNullOrBlank()
    val (toolIcon, toolTint) = pickToolIcon(toolName)
    val statusColor = when (status) {
        "running" -> UltimatoolColors.IndigoSoft
        "error", "denied" -> UltimatoolColors.RoseError
        else -> UltimatoolColors.EmeraldOk
    }
    val statusLabel = when (status) {
        "running" -> "Running"
        "denied" -> "Denied"
        "error" -> "Error"
        else -> "Done"
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .border(
                    1.dp,
                    if (status == "error" || status == "denied") UltimatoolColors.RoseError.copy(alpha = 0.65f)
                    else if (status == "running") UltimatoolColors.IndigoAccent.copy(alpha = 0.65f)
                    else MaterialTheme.colorScheme.outline,
                    RoundedCornerShape(12.dp)
                )
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(enabled = hasDetails) { open = !open }
                    .padding(horizontal = 11.dp, vertical = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                when (status) {
                    "running" -> CircularProgressIndicator(
                        modifier = Modifier.size(14.dp),
                        strokeWidth = 2.dp,
                        color = UltimatoolColors.IndigoSoft
                    )
                    "error", "denied" -> Icon(
                        Icons.Default.Cancel,
                        contentDescription = null,
                        tint = UltimatoolColors.RoseError,
                        modifier = Modifier.size(15.dp)
                    )
                    else -> Icon(
                        Icons.Default.CheckCircle,
                        contentDescription = null,
                        tint = UltimatoolColors.EmeraldOk,
                        modifier = Modifier.size(15.dp)
                    )
                }
                Icon(toolIcon, contentDescription = null, tint = toolTint, modifier = Modifier.size(14.dp))
                Text(
                    text = toolName,
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = statusLabel,
                    fontSize = 9.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = statusColor,
                    modifier = Modifier
                        .clip(RoundedCornerShape(999.dp))
                        .background(statusColor.copy(alpha = 0.14f))
                        .padding(horizontal = 6.dp, vertical = 1.5.dp)
                )
                if (msg.content.isNotBlank()) {
                    Text(
                        text = msg.content,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                } else {
                    Spacer(Modifier.weight(1f))
                }
                msg.decidedBy?.let { by ->
                    Text(
                        text = by,
                        fontSize = 9.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(999.dp))
                            .padding(horizontal = 5.dp, vertical = 1.dp)
                    )
                }
                if (hasDetails) {
                    Icon(
                        if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(16.dp)
                    )
                }
            }

            if (msg.mapTab != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 11.dp, end = 11.dp, bottom = 8.dp),
                    horizontalArrangement = Arrangement.End
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.16f))
                            .clickable(onClick = onOpenWorkspace)
                            .padding(horizontal = 8.dp, vertical = 3.dp)
                    ) {
                        Text(
                            text = "Open ${if (msg.mapTab == "flowcharts") "Flowchart" else "Mind map"}${msg.mapId?.let { " #$it" } ?: ""}",
                            fontSize = 10.5.sp,
                            fontWeight = FontWeight.Medium,
                            color = UltimatoolColors.IndigoSoft
                        )
                        Icon(
                            Icons.AutoMirrored.Filled.OpenInNew,
                            contentDescription = null,
                            tint = UltimatoolColors.IndigoSoft,
                            modifier = Modifier.size(11.dp)
                        )
                    }
                }
            }

            if (open && hasDetails) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .border(0.5.dp, MaterialTheme.colorScheme.outline)
                        .background(MaterialTheme.colorScheme.background.copy(alpha = 0.65f))
                        .padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    msg.toolInput?.takeIf { it.isNotBlank() }?.let { inp ->
                        ToolCodeSection(
                            title = "ARGUMENTS",
                            body = inp,
                            titleColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            onCopy = { onCopyText(inp) }
                        )
                    }
                    msg.toolOutput?.takeIf { it.isNotBlank() }?.let { out ->
                        ToolCodeSection(
                            title = when (status) {
                                "denied" -> "BLOCKED REASON"
                                "error" -> "ERROR OUTPUT"
                                else -> "OUTPUT"
                            },
                            body = out,
                            titleColor = if (status == "error" || status == "denied") UltimatoolColors.RoseError
                            else MaterialTheme.colorScheme.onSurfaceVariant,
                            onCopy = { onCopyText(out) }
                        )
                    }
                }
            }
        }

        if (mapPreview != null && mapPreview.nodes.isNotEmpty()) {
            DesktopInlineMapCard(preview = mapPreview, onOpenWorkspace = onOpenWorkspace)
        }
    }
}

@Composable
private fun ToolCodeSection(
    title: String,
    body: String,
    titleColor: Color,
    onCopy: () -> Unit
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(title, fontSize = 10.sp, fontWeight = FontWeight.Bold, color = titleColor)
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp),
                modifier = Modifier.clickable(onClick = onCopy)
            ) {
                Icon(Icons.Default.ContentCopy, contentDescription = "Copy", modifier = Modifier.size(11.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("Copy", fontSize = 10.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 220.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(MaterialTheme.colorScheme.surface)
                .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                .verticalScroll(rememberScrollState())
                .padding(8.dp)
        ) {
            Text(
                text = body.take(2500),
                fontSize = 11.sp,
                lineHeight = 15.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurface
            )
        }
    }
}

/**
 * Port of Desktop Ultimatool `ChatCards.tsx` -> `HookCard`.
 */
@Composable
fun DesktopHookCard(msg: UiChatMessage) {
    var open by remember(msg.id) { mutableStateOf(false) }
    val outcome = msg.hookOutcome ?: "reminder"
    val isBlocked = outcome == "blocked" || outcome == "failed" || msg.isError
    val accent = if (isBlocked) UltimatoolColors.RoseError else AmberAccent

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.85f))
            .border(1.dp, accent.copy(alpha = 0.55f), RoundedCornerShape(10.dp))
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(enabled = msg.content.isNotBlank()) { open = !open }
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Icon(Icons.Default.Security, contentDescription = null, tint = accent, modifier = Modifier.size(14.dp))
            Text(
                text = "HOOK",
                fontSize = 9.5.sp,
                fontWeight = FontWeight.Bold,
                color = accent,
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .border(0.8.dp, accent.copy(alpha = 0.7f), RoundedCornerShape(999.dp))
                    .padding(horizontal = 5.dp, vertical = 1.dp)
            )
            Text(
                text = msg.meta ?: "hook",
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1
            )
            msg.hookPoint?.let { pt ->
                Text("· $pt", fontSize = 10.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            }
            if (!open && msg.content.isNotBlank()) {
                Text(
                    text = msg.content.replace(Regex("\\s+"), " ").trim(),
                    fontSize = 11.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
            } else {
                Spacer(Modifier.weight(1f))
            }
            Text(
                text = outcome,
                fontSize = 9.5.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(MaterialTheme.colorScheme.surface)
                    .padding(horizontal = 6.dp, vertical = 1.5.dp)
            )
            if (msg.content.isNotBlank()) {
                Icon(
                    if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(15.dp)
                )
            }
        }
        if (open && msg.content.isNotBlank()) {
            Text(
                text = msg.content,
                fontSize = 11.5.sp,
                lineHeight = 16.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .fillMaxWidth()
                    .border(0.5.dp, MaterialTheme.colorScheme.outline)
                    .padding(10.dp)
            )
        }
    }
}

/**
 * Port of Desktop Ultimatool `ChatCards.tsx` -> `CallbackCard`.
 */
@Composable
fun DesktopCallbackCard(msg: UiChatMessage) {
    val kind = msg.inboundKind ?: if (msg.isError) "error" else "callback"
    val (badge, icon, color) = when (kind) {
        "monitor" -> Triple("MONITOR", Icons.Default.DesktopWindows, CyanAccent)
        "agent" -> Triple("AGENT", Icons.Default.SmartToy, VioletAccent)
        "telegram" -> Triple("TELEGRAM", Icons.AutoMirrored.Filled.Send, BlueAccent)
        "voice" -> Triple("VOICE", Icons.Default.Mic, BlueAccent)
        "pipeline" -> Triple("PIPELINE", Icons.Default.AccountTree, AmberAccent)
        "notice" -> Triple("NOTICE", Icons.Default.Notifications, MaterialTheme.colorScheme.onSurfaceVariant)
        "verification_pass" -> Triple("VERIFIED", Icons.Default.CheckCircle, UltimatoolColors.EmeraldOk)
        "compaction" -> Triple("COMPACTED", Icons.Default.Compress, UltimatoolColors.EmeraldOk)
        "error" -> Triple("ERROR", Icons.Default.ErrorOutline, UltimatoolColors.RoseError)
        else -> Triple("CALLBACK", Icons.Default.Notifications, CyanAccent)
    }
    val metaTrim = (msg.meta ?: "").trim()
    val showMeta = metaTrim.isNotEmpty() &&
        !metaTrim.equals(badge, ignoreCase = true) &&
        !metaTrim.equals(kind, ignoreCase = true)

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(
                if (kind == "error") UltimatoolColors.RoseError.copy(alpha = 0.08f)
                else MaterialTheme.colorScheme.surface.copy(alpha = 0.85f)
            )
            .border(1.dp, color.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(13.dp))
            Text(
                text = badge,
                fontSize = 9.5.sp,
                fontWeight = FontWeight.Bold,
                color = color,
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .border(0.8.dp, color.copy(alpha = 0.75f), RoundedCornerShape(999.dp))
                    .padding(horizontal = 6.dp, vertical = 1.dp)
            )
            if (showMeta) {
                Text(
                    text = metaTrim,
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Medium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
            } else {
                Spacer(Modifier.weight(1f))
            }
            Text(
                text = formatShortTime(msg.timestampMs),
                fontSize = 10.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        Text(
            text = msg.content,
            fontSize = 12.5.sp,
            lineHeight = 17.sp,
            color = if (kind == "error") UltimatoolColors.RoseError else MaterialTheme.colorScheme.onSurface
        )
    }
}

/**
 * Port of Desktop Ultimatool `ChatCards.tsx` -> `ThinkingBlock`.
 */
@Composable
fun DesktopThinkingBlock(
    thinking: String,
    live: Boolean = false
) {
    var open by remember(live) { mutableStateOf(live) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(VioletAccent.copy(alpha = 0.07f))
            .border(1.dp, VioletAccent.copy(alpha = 0.35f), RoundedCornerShape(10.dp))
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { open = !open }
                .padding(horizontal = 10.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            if (live) {
                CircularProgressIndicator(
                    modifier = Modifier.size(13.dp),
                    strokeWidth = 1.8.dp,
                    color = VioletAccent
                )
            } else {
                Icon(Icons.Default.Psychology, contentDescription = null, tint = VioletAccent, modifier = Modifier.size(15.dp))
            }
            Text(
                text = if (live) "Thinking…" else "Thought process",
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onSurface
            )
            Text(
                text = "(${thinking.length} chars)",
                fontSize = 10.5.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Spacer(Modifier.weight(1f))
            Icon(
                if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(15.dp)
            )
        }
        if (open) {
            Text(
                text = thinking,
                fontSize = 12.sp,
                lineHeight = 17.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .fillMaxWidth()
                    .border(0.5.dp, VioletAccent.copy(alpha = 0.25f))
                    .padding(10.dp)
            )
        }
    }
}

/**
 * Port of Desktop Ultimatool `ChatCards.tsx` -> `MessageActionBar`.
 */
@Composable
fun DesktopMessageActionBar(
    text: String,
    selected: Boolean,
    usageSummary: String? = null,
    onCopy: (String) -> Unit,
    onExportMd: (String) -> Unit,
    onToggleSelect: () -> Unit
) {
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1500)
            copied = false
        }
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        ActionChip(
            icon = if (copied) Icons.Default.Check else Icons.Default.ContentCopy,
            label = if (copied) "Copied" else "Copy",
            tint = if (copied) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.onSurfaceVariant,
            onClick = {
                onCopy(text)
                copied = true
            }
        )
        ActionChip(
            icon = Icons.Default.Download,
            label = ".md",
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            onClick = { onExportMd(text) }
        )
        ActionChip(
            icon = if (selected) Icons.Default.CheckBox else Icons.Default.CheckBoxOutlineBlank,
            label = if (selected) "Selected" else "Select",
            tint = if (selected) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.onSurfaceVariant,
            onClick = onToggleSelect
        )
        if (!usageSummary.isNullOrBlank()) {
            Spacer(Modifier.weight(1f))
            Text(
                text = usageSummary,
                fontSize = 10.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun ActionChip(
    icon: ImageVector,
    label: String,
    tint: Color,
    onClick: () -> Unit
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(3.dp),
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 5.dp, vertical = 3.dp)
    ) {
        Icon(icon, contentDescription = label, tint = tint, modifier = Modifier.size(13.dp))
        Text(label, fontSize = 11.sp, color = tint)
    }
}

/**
 * Port of Desktop Ultimatool RAW Mode `turn_prompt` inspector card.
 */
@Composable
fun DesktopTurnPromptCard(
    msg: UiChatMessage,
    onCopy: (String) -> Unit
) {
    var open by remember(msg.id) { mutableStateOf(false) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(AmberAccent.copy(alpha = 0.08f))
            .border(1.dp, AmberAccent.copy(alpha = 0.5f), RoundedCornerShape(10.dp))
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { open = !open }
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Icon(Icons.Default.DataObject, contentDescription = null, tint = AmberAccent, modifier = Modifier.size(14.dp))
            Text(
                text = "RAW PROMPT",
                fontSize = 9.5.sp,
                fontWeight = FontWeight.Bold,
                color = AmberAccent
            )
            Text(
                text = msg.content,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Icon(
                if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(15.dp)
            )
        }
        if (open) {
            val payload = msg.rawPromptJson ?: msg.content
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(10.dp)
            ) {
                ToolCodeSection(
                    title = msg.meta ?: "TURN PROMPT JSON",
                    body = payload,
                    titleColor = AmberAccent,
                    onCopy = { onCopy(payload) }
                )
            }
        }
    }
}

/**
 * Port of Desktop Ultimatool `InlineMapCard.tsx` for inline Flowchart & Mind Map previews.
 */
@Composable
fun DesktopInlineMapCard(
    preview: MapPreviewData,
    onOpenWorkspace: () -> Unit
) {
    val isFlowchart = preview.kind == "flowchart"
    val nodes = preview.nodes.filter { it.kind != "topic" }.take(8)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surface)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
            .padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.weight(1f)
            ) {
                Icon(
                    if (isFlowchart) Icons.Default.AccountTree else Icons.Default.Hub,
                    contentDescription = null,
                    tint = if (isFlowchart) UltimatoolColors.EmeraldOk else VioletAccent,
                    modifier = Modifier.size(14.dp)
                )
                Text(
                    text = "${if (isFlowchart) "Flowchart" else "Mind Map"} #${preview.id} · ${preview.title}",
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Text(
                text = "Open ↗",
                fontSize = 10.5.sp,
                color = UltimatoolColors.IndigoSoft,
                modifier = Modifier.clickable(onClick = onOpenWorkspace)
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            nodes.forEachIndexed { idx, node ->
                val isDone = node.state == "done"
                val isActive = node.active || (!isDone && node.kind != "start" && node.kind != "end" && idx == nodes.indexOfFirst { it.state != "done" && it.kind != "start" })
                val stroke = when {
                    isDone -> UltimatoolColors.EmeraldOk
                    isActive -> UltimatoolColors.IndigoAccent
                    else -> MaterialTheme.colorScheme.outline
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    modifier = Modifier
                        .clip(RoundedCornerShape(if (node.kind == "start" || node.kind == "end") 999.dp else 8.dp))
                        .background(stroke.copy(alpha = 0.12f))
                        .border(1.dp, stroke, RoundedCornerShape(if (node.kind == "start" || node.kind == "end") 999.dp else 8.dp))
                        .padding(horizontal = 8.dp, vertical = 5.dp)
                ) {
                    if (isDone) {
                        Icon(Icons.Default.Check, contentDescription = null, tint = UltimatoolColors.EmeraldOk, modifier = Modifier.size(11.dp))
                    }
                    Text(
                        text = node.text.take(24),
                        fontSize = 11.sp,
                        maxLines = 1
                    )
                }
                if (isFlowchart && idx < nodes.lastIndex) {
                    Icon(
                        Icons.AutoMirrored.Filled.ArrowForward,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(12.dp)
                    )
                }
            }
        }
    }
}

/**
 * Port of Desktop Ultimatool `PinnedPlanBar.tsx` pinned below the top bar during active plans.
 */
@Composable
fun DesktopPinnedPlanBar(
    plan: MapPreviewData,
    onOpenFullCanvas: () -> Unit,
    onDismiss: () -> Unit
) {
    var collapsed by remember(plan.id) { mutableStateOf(false) }
    val nodes = plan.nodes.filter { it.kind != "topic" }
    val steps = nodes.filter { it.kind != "start" && it.kind != "end" }
    val doneCount = steps.count { it.state == "done" }
    val isCompleted = plan.state == "done" || (steps.isNotEmpty() && doneCount == steps.size)
    val pulse = rememberInfiniteTransition(label = "planPulse")
    val pulseAlpha by pulse.animateFloat(
        initialValue = 0.35f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(800, easing = FastOutSlowInEasing), RepeatMode.Reverse),
        label = "pulseAlpha"
    )

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .border(0.5.dp, MaterialTheme.colorScheme.outline)
            .padding(horizontal = 10.dp, vertical = 7.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Icon(
                Icons.Default.AccountTree,
                contentDescription = null,
                tint = if (isCompleted) UltimatoolColors.EmeraldOk else UltimatoolColors.IndigoSoft,
                modifier = Modifier.size(14.dp)
            )
            Text(
                text = if (isCompleted) "PLAN COMPLETED" else "DEBUG PIPELINE",
                fontSize = 10.5.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold
            )
            Text(
                text = "· #${plan.id}",
                fontSize = 10.5.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Text(
                text = "${doneCount}/${steps.size.coerceAtLeast(1)}",
                fontSize = 10.sp,
                fontFamily = FontFamily.Monospace,
                color = UltimatoolColors.EmeraldOk,
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(UltimatoolColors.EmeraldOk.copy(alpha = 0.14f))
                    .padding(horizontal = 6.dp, vertical = 1.dp)
            )
            Spacer(Modifier.weight(1f))
            Text(
                text = "Canvas ↗",
                fontSize = 10.5.sp,
                color = UltimatoolColors.IndigoSoft,
                modifier = Modifier.clickable(onClick = onOpenFullCanvas)
            )
            Icon(
                if (collapsed) Icons.Default.ExpandMore else Icons.Default.ExpandLess,
                contentDescription = "Toggle plan bar",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .size(18.dp)
                    .clickable { collapsed = !collapsed }
            )
            Icon(
                Icons.Default.Close,
                contentDescription = "Dismiss plan bar",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .size(16.dp)
                    .clickable(onClick = onDismiss)
            )
        }
        if (!collapsed && nodes.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                nodes.forEachIndexed { idx, n ->
                    val isStart = n.kind == "start"
                    val isEnd = n.kind == "end"
                    val isDone = isCompleted || n.state == "done" || isStart
                    val isActive = !isCompleted && (n.active || (!isDone && !isEnd && idx == nodes.indexOfFirst { it.state != "done" && it.kind != "start" }))
                    val borderColor = when {
                        isActive -> UltimatoolColors.IndigoAccent
                        isDone && (!isEnd || isCompleted) -> UltimatoolColors.EmeraldOk
                        else -> MaterialTheme.colorScheme.outline
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        modifier = Modifier
                            .clip(RoundedCornerShape(if (isStart || isEnd) 999.dp else 7.dp))
                            .background(borderColor.copy(alpha = 0.14f))
                            .border(1.dp, borderColor, RoundedCornerShape(if (isStart || isEnd) 999.dp else 7.dp))
                            .padding(horizontal = 7.dp, vertical = 4.dp)
                    ) {
                        if (isActive) {
                            Box(
                                modifier = Modifier
                                    .size(7.dp)
                                    .alpha(pulseAlpha)
                                    .clip(CircleShape)
                                    .background(UltimatoolColors.IndigoAccent)
                            )
                        } else if (isDone && (!isEnd || isCompleted)) {
                            Icon(Icons.Default.Check, contentDescription = null, tint = UltimatoolColors.EmeraldOk, modifier = Modifier.size(11.dp))
                        }
                        Text(
                            text = when {
                                isStart -> "Start"
                                isEnd -> "Done"
                                else -> n.text.take(22)
                            },
                            fontSize = 10.5.sp,
                            maxLines = 1
                        )
                    }
                    if (idx < nodes.lastIndex) {
                        Icon(
                            Icons.AutoMirrored.Filled.ArrowForward,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(11.dp)
                        )
                    }
                }
            }
        }
    }
}

/**
 * Port of Desktop Ultimatool `Workspace.tsx` -> `pending-ask-card`
 * supporting Plan/Protocol Approval (`Approve Plan` / `Reject`) and Tool Permission (`Allow once` / `Always allow` / `Deny`).
 */
@Composable
fun DesktopPendingAskCard(
    ask: RustPendingAsk,
    onAnswer: (String) -> Unit
) {
    val borderColor = if (ask.isPlanOrProtocol) UltimatoolColors.IndigoAccent else AmberAccent
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 14.dp, vertical = 6.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.5.dp, borderColor, RoundedCornerShape(12.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(
                Icons.Default.Security,
                contentDescription = null,
                tint = borderColor,
                modifier = Modifier.size(16.dp)
            )
            Text(
                text = if (ask.isPlanOrProtocol) "Plan / Protocol Approval:" else "Approval Required:",
                fontSize = 12.5.sp,
                fontWeight = FontWeight.Bold
            )
            Text(
                text = ask.toolName,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                color = UltimatoolColors.IndigoSoft,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        if (ask.summary.isNotBlank()) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 110.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(MaterialTheme.colorScheme.background)
                    .verticalScroll(rememberScrollState())
                    .padding(8.dp)
            ) {
                Text(
                    text = ask.summary,
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurface
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            if (ask.isPlanOrProtocol) {
                Button(
                    onClick = { onAnswer("once") },
                    colors = ButtonDefaults.buttonColors(containerColor = UltimatoolColors.EmeraldOk),
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    modifier = Modifier.weight(1f)
                ) {
                    Icon(Icons.Default.Check, contentDescription = null, modifier = Modifier.size(15.dp))
                    Spacer(Modifier.width(4.dp))
                    Text("Approve Plan", fontSize = 12.sp)
                }
                OutlinedButton(
                    onClick = { onAnswer("deny") },
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                    modifier = Modifier.weight(1f)
                ) {
                    Icon(Icons.Default.Close, contentDescription = null, modifier = Modifier.size(15.dp))
                    Spacer(Modifier.width(4.dp))
                    Text("Reject", fontSize = 12.sp)
                }
            } else {
                Button(
                    onClick = { onAnswer("once") },
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                    modifier = Modifier.weight(1f)
                ) {
                    Text("Allow once", fontSize = 11.5.sp, maxLines = 1)
                }
                Button(
                    onClick = { onAnswer("always") },
                    colors = ButtonDefaults.buttonColors(containerColor = UltimatoolColors.EmeraldOk),
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                    modifier = Modifier.weight(1f)
                ) {
                    Text("Always", fontSize = 11.5.sp, maxLines = 1)
                }
                OutlinedButton(
                    onClick = { onAnswer("deny") },
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                    modifier = Modifier.weight(0.8f)
                ) {
                    Text("Deny", fontSize = 11.5.sp, maxLines = 1)
                }
            }
        }
    }
}

/**
 * Port of Desktop Ultimatool `ChatComposer.tsx` Slash Command autocomplete popup.
 */
@Composable
fun SlashCommandPopup(
    query: String,
    onSelect: (SlashCommandItem) -> Unit
) {
    val matches = remember(query) {
        val q = query.trim().lowercase()
        ANDROID_SLASH_COMMANDS.filter { it.cmd.startsWith(q) || it.description.lowercase().contains(q.removePrefix("/")) }
            .take(6)
    }
    if (matches.isEmpty()) return
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 14.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surface)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(12.dp))
            .padding(vertical = 4.dp)
    ) {
        matches.forEach { item ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { onSelect(item) }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(
                    text = item.usage,
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                    color = UltimatoolColors.IndigoSoft
                )
                Text(
                    text = item.description,
                    fontSize = 11.5.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}
