package dev.ultimatool.android.ui

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.AttachFile
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.DarkMode
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.LightMode
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.MapPreviewData
import dev.ultimatool.android.agent.PendingToolApproval
import dev.ultimatool.android.agent.RustPendingAsk
import dev.ultimatool.android.agent.UiChatMessage
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.voice.VoiceInputState

@Composable
fun ChatScreen(
    activeTargetLabel: String,
    activeModelLabel: String,
    connected: Boolean,
    pipelineMode: HarnessPipelineMode,
    darkTheme: Boolean,
    showDotGrid: Boolean,
    messages: List<UiChatMessage>,
    draftText: String,
    running: Boolean,
    statusText: String,
    provisioningStatus: String? = null,
    remoteClosedHostName: String? = null,
    onOpenRemoteSession: (() -> Unit)? = null,
    pendingApproval: PendingToolApproval?,
    pendingAsk: RustPendingAsk? = null,
    activePlan: MapPreviewData? = null,
    mapPreviews: Map<Long, MapPreviewData> = emptyMap(),
    pendingAttachments: List<String> = emptyList(),
    voiceState: VoiceInputState,
    onDraftChange: (String) -> Unit,
    onOpenDrawer: () -> Unit,
    onToggleTheme: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenWorkspace: () -> Unit = {},
    onExportMd: ((String) -> Unit)? = null,
    onAttachClick: () -> Unit = {},
    onRemoveAttachment: (Int) -> Unit = {},
    onDismissActivePlan: () -> Unit = {},
    onSendText: (String) -> Unit,
    onStopRun: (() -> Unit)? = null,
    onResolveApproval: (Boolean) -> Unit,
    onAnswerAsk: ((String) -> Unit)? = null,
    onVoiceHoldStart: () -> Unit,
    onVoiceHoldRelease: () -> Unit
) {
    val listState = rememberLazyListState()
    val clipboard = LocalClipboardManager.current
    var rawMode by remember { mutableStateOf(false) }
    var selectedMsgIds by remember { mutableStateOf<Set<String>>(emptySet()) }

    val visibleMessages = remember(messages, rawMode) {
        if (rawMode) messages else messages.filter { it.role != "turn_prompt" }
    }

    val lastMsg = visibleMessages.lastOrNull()
    val streamProgressKey = (lastMsg?.content?.length ?: 0) + (lastMsg?.thinking?.length ?: 0)
    LaunchedEffect(visibleMessages.size, streamProgressKey, running) {
        val total = visibleMessages.size + if (running) 1 else 0
        if (total > 0) {
            listState.animateScrollToItem(total - 1)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .engineeringDotGrid(darkTheme = darkTheme, enabled = showDotGrid)
    ) {
        // Slim Ultimatool v2 top bar (matching docs/design/mobile-v1/01 & 03)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .border(0.5.dp, MaterialTheme.colorScheme.outline)
                .padding(horizontal = 8.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.weight(1f)
            ) {
                IconButton(onClick = onOpenDrawer, modifier = Modifier.size(36.dp)) {
                    Icon(Icons.Default.Menu, contentDescription = "Open Sidebar")
                }
                UltimatoolLogoMark(size = 26.dp)
                Column(modifier = Modifier.clickable(onClick = onOpenDrawer)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Ultimatool", fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold)
                        if (pipelineMode != HarnessPipelineMode.NORMAL) {
                            Text(
                                text = pipelineMode.label,
                                fontSize = 10.sp,
                                fontFamily = FontFamily.Monospace,
                                color = UltimatoolColors.IndigoSoft,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.18f))
                                    .padding(horizontal = 5.dp, vertical = 1.dp)
                            )
                        }
                    }
                    StatusPill(
                        text = if (running) statusText else activeTargetLabel,
                        dotColor = if (connected) UltimatoolColors.EmeraldOk else UltimatoolColors.IndigoSoft
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "RAW",
                    fontSize = 10.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Bold,
                    color = if (rawMode) Color(0xFFF59E0B) else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .background(
                            if (rawMode) Color(0xFFF59E0B).copy(alpha = 0.16f)
                            else MaterialTheme.colorScheme.surfaceVariant
                        )
                        .border(
                            0.8.dp,
                            if (rawMode) Color(0xFFF59E0B) else MaterialTheme.colorScheme.outline,
                            RoundedCornerShape(6.dp)
                        )
                        .clickable { rawMode = !rawMode }
                        .padding(horizontal = 7.dp, vertical = 4.dp)
                )
                IconButton(onClick = onToggleTheme, modifier = Modifier.size(36.dp)) {
                    Icon(
                        if (darkTheme) Icons.Default.LightMode else Icons.Default.DarkMode,
                        contentDescription = "Toggle Theme",
                        modifier = Modifier.size(19.dp)
                    )
                }
            }
        }

        // Pinned Plan / Debug Pipeline Bar (port of PinnedPlanBar.tsx)
        if (activePlan != null) {
            DesktopPinnedPlanBar(
                plan = activePlan,
                onOpenFullCanvas = onOpenWorkspace,
                onDismiss = onDismissActivePlan
            )
        }

        // Engineering Chat Stream
        LazyColumn(
            state = listState,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            if (messages.isEmpty()) {
                item {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 36.dp)
                            .clip(RoundedCornerShape(14.dp))
                            .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.9f))
                            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(14.dp))
                            .padding(18.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            UltimatoolLogoMark(size = 32.dp)
                            Column {
                                Text("Harness Ultimatool", fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                                Text(
                                    activeModelLabel,
                                    fontSize = 11.5.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                        Text(
                            "Swipe from the left or tap ☰ to switch between Local Linux and any remote PC daemon. " +
                                "Hold the microphone button to dictate directly into the input box via Android STT.",
                            fontSize = 13.sp,
                            lineHeight = 19.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }
            items(visibleMessages, key = { it.id }) { msg ->
                val isSelected = msg.id in selectedMsgIds
                when (msg.role) {
                    "user" -> UserPromptCard(msg)
                    "tool" -> DesktopToolCallCard(
                        msg = msg,
                        mapPreview = msg.mapId?.let { mapPreviews[it] },
                        onCopyText = { txt -> clipboard.setText(AnnotatedString(txt)) },
                        onOpenWorkspace = onOpenWorkspace
                    )
                    "hook" -> DesktopHookCard(msg)
                    "callback" -> DesktopCallbackCard(msg)
                    "turn_prompt" -> DesktopTurnPromptCard(
                        msg = msg,
                        onCopy = { txt -> clipboard.setText(AnnotatedString(txt)) }
                    )
                    "system" -> StripedEventRow(msg)
                    else -> AssistantStreamItem(
                        msg = msg,
                        liveThinking = running && msg.id == visibleMessages.lastOrNull()?.id && msg.content.isBlank(),
                        selected = isSelected,
                        onCopy = { txt -> clipboard.setText(AnnotatedString(txt)) },
                        onExportMd = { txt ->
                            if (onExportMd != null) onExportMd(txt)
                            else clipboard.setText(AnnotatedString(txt))
                        },
                        onToggleSelect = {
                            selectedMsgIds = if (isSelected) selectedMsgIds - msg.id else selectedMsgIds + msg.id
                        }
                    )
                }
            }
            if (running) {
                item(key = "__live_activity__") {
                    LiveTurnActivityRow(statusText = statusText.ifBlank { "Waiting for response…" })
                }
            }
        }

        // Desktop-parity Pending Ask Card (Plan/Protocol Approval or Tool Permission)
        if (pendingAsk != null && onAnswerAsk != null) {
            DesktopPendingAskCard(ask = pendingAsk, onAnswer = onAnswerAsk)
        }

        // Closed remote conversation banner with green/red indicator & "Open on <PC>" button (CON-254)
        if (remoteClosedHostName != null && onOpenRemoteSession != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 4.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(1.dp, UltimatoolColors.RoseError.copy(alpha = 0.7f), RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "● Closed on $remoteClosedHostName — open to continue",
                    fontSize = 12.sp,
                    color = UltimatoolColors.RoseError,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(end = 8.dp)
                )
                Button(
                    onClick = onOpenRemoteSession,
                    shape = RoundedCornerShape(8.dp),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                ) {
                    Text("Open", fontSize = 12.sp, maxLines = 1, softWrap = false)
                }
            }
        }

        // Zero Trust Tool Approval Card (matching mobile_v1_03)
        if (pendingApproval != null) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 6.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(1.5.dp, UltimatoolColors.IndigoAccent, RoundedCornerShape(12.dp))
                    .padding(14.dp)
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Icon(
                        Icons.Default.Security,
                        contentDescription = null,
                        tint = UltimatoolColors.IndigoSoft,
                        modifier = Modifier.size(16.dp)
                    )
                    Text(
                        "Tool Approval Required · ${pendingApproval.call.name}",
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 13.sp
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    pendingApproval.call.arguments.toString(),
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.background)
                        .padding(8.dp)
                )
                Spacer(Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                    Button(
                        onClick = { onResolveApproval(true) },
                        colors = ButtonDefaults.buttonColors(containerColor = UltimatoolColors.EmeraldOk),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.weight(1f)
                    ) {
                        Icon(Icons.Default.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                        Text(" Allow")
                    }
                    OutlinedButton(
                        onClick = { onResolveApproval(false) },
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.weight(1f)
                    ) {
                        Icon(Icons.Default.Close, contentDescription = null, modifier = Modifier.size(16.dp))
                        Text(" Deny")
                    }
                }
            }
        }

        // Compact Voice STT Status Banner (shows while holding mic or on STT error)
        if (voiceState.listening || voiceState.error != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 4.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(
                        1.dp,
                        if (voiceState.error != null) MaterialTheme.colorScheme.error else UltimatoolColors.IndigoAccent,
                        RoundedCornerShape(10.dp)
                    )
                    .padding(horizontal = 12.dp, vertical = 7.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = voiceState.error ?: "🎙 Listening… live transcribing into input",
                    fontSize = 12.sp,
                    color = if (voiceState.error != null) MaterialTheme.colorScheme.error else UltimatoolColors.IndigoSoft,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                if (voiceState.listening) {
                    Text(
                        "Release to finish",
                        fontSize = 11.sp,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }

        val inputLocked = !provisioningStatus.isNullOrBlank()

        // Slash command autocomplete popup when typing `/` (port of ChatComposer.tsx)
        if (!inputLocked && draftText.startsWith("/") && !draftText.contains(" ")) {
            SlashCommandPopup(
                query = draftText,
                onSelect = { item ->
                    when (item.cmd) {
                        "/settings" -> {
                            onDraftChange("")
                            onOpenSettings()
                        }
                        "/workspace" -> {
                            onDraftChange("")
                            onOpenWorkspace()
                        }
                        else -> onDraftChange("${item.cmd} ")
                    }
                }
            )
        }

        // Adapter / Linux setup spinner banner ("бублик загрузки") locking chat input while installing
        if (inputLocked) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 6.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(1.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.7f), RoundedCornerShape(12.dp))
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                CircularProgressIndicator(
                    modifier = Modifier.size(24.dp),
                    strokeWidth = 2.8.dp,
                    color = UltimatoolColors.IndigoAccent
                )
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    val isRestoring = provisioningStatus.orEmpty().contains("Restoring", ignoreCase = true)
                    Text(
                        text = if (isRestoring) "Waking up Linux workspace…" else "Setting up adapters…",
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSurface
                    )
                    Text(
                        text = provisioningStatus.orEmpty(),
                        fontSize = 11.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }

        // Floating Desktop-Inherited Composer Card (matching mobile_v1_01 & 03)
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(horizontal = 12.dp, vertical = 8.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(
                    MaterialTheme.colorScheme.surfaceVariant.copy(alpha = if (inputLocked) 0.55f else 1f)
                )
                .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(16.dp))
                .padding(horizontal = 10.dp, vertical = 8.dp)
        ) {
            if (pendingAttachments.isNotEmpty()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(bottom = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    pendingAttachments.forEachIndexed { idx, name ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.16f))
                                .border(0.8.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.6f), RoundedCornerShape(8.dp))
                                .padding(horizontal = 8.dp, vertical = 4.dp)
                        ) {
                            Icon(
                                Icons.Default.AttachFile,
                                contentDescription = null,
                                tint = UltimatoolColors.IndigoSoft,
                                modifier = Modifier.size(12.dp)
                            )
                            Text(
                                text = name,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = MaterialTheme.colorScheme.onSurface,
                                maxLines = 1
                            )
                            Icon(
                                Icons.Default.Close,
                                contentDescription = "Remove attachment",
                                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier
                                    .size(13.dp)
                                    .clickable { onRemoveAttachment(idx) }
                            )
                        }
                    }
                }
            }
            OutlinedTextField(
                value = draftText,
                onValueChange = { if (!inputLocked) onDraftChange(it) },
                enabled = !inputLocked,
                placeholder = {
                    Text(
                        if (inputLocked) "Installing adapters… input locked" else "Ask Ultimatool or hold mic…",
                        fontSize = 13.5.sp
                    )
                },
                modifier = Modifier.fillMaxWidth(),
                maxLines = 4,
                colors = OutlinedTextFieldDefaults.colors(
                    focusedBorderColor = Color.Transparent,
                    unfocusedBorderColor = Color.Transparent,
                    disabledBorderColor = Color.Transparent,
                    focusedContainerColor = Color.Transparent,
                    unfocusedContainerColor = Color.Transparent,
                    disabledContainerColor = Color.Transparent
                )
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 4.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.weight(1f)
                ) {
                    IconButton(
                        onClick = onAttachClick,
                        enabled = !inputLocked,
                        modifier = Modifier.size(30.dp)
                    ) {
                        Icon(
                            Icons.Default.AttachFile,
                            contentDescription = "Attach file",
                            modifier = Modifier.size(18.dp),
                            tint = if (pendingAttachments.isNotEmpty()) UltimatoolColors.IndigoSoft
                            else MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Text(
                        text = activeModelLabel,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .background(MaterialTheme.colorScheme.surface)
                            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                            .clickable(onClick = onOpenSettings)
                            .padding(horizontal = 8.dp, vertical = 4.dp)
                    )
                }

                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (running && onStopRun != null) {
                        Box(
                            modifier = Modifier
                                .size(38.dp)
                                .clip(CircleShape)
                                .background(UltimatoolColors.RoseError)
                                .clickable(onClick = onStopRun),
                            contentAlignment = Alignment.Center
                        ) {
                            Icon(
                                Icons.Default.Stop,
                                contentDescription = "Stop",
                                tint = Color.White,
                                modifier = Modifier.size(18.dp)
                            )
                        }
                    } else if (!inputLocked && (draftText.isNotBlank() || pendingAttachments.isNotEmpty()) && !voiceState.listening) {
                        Box(
                            modifier = Modifier
                                .size(38.dp)
                                .clip(CircleShape)
                                .background(MaterialTheme.colorScheme.primary)
                                .clickable(enabled = !running && !inputLocked) {
                                    val toSend = draftText.trim()
                                    if (toSend.isNotEmpty() || pendingAttachments.isNotEmpty()) {
                                        onDraftChange("")
                                        onSendText(toSend)
                                    }
                                },
                            contentAlignment = Alignment.Center
                        ) {
                            Icon(
                                Icons.AutoMirrored.Filled.Send,
                                contentDescription = "Send",
                                tint = Color.White,
                                modifier = Modifier.size(18.dp)
                            )
                        }
                    }

                    // Telegram-style Hold-to-Speak Microphone Button with live RMS concentric ripples (journal#3173)
                    TelegramVoiceMicButton(
                        listening = if (inputLocked) false else voiceState.listening,
                        rmsLevel = if (inputLocked) 0f else voiceState.rmsLevel,
                        onHoldStart = { if (!inputLocked) onVoiceHoldStart() },
                        onHoldRelease = { if (!inputLocked) onVoiceHoldRelease() }
                    )
                }
            }
        }
    }
}

@Composable
private fun TelegramVoiceMicButton(
    listening: Boolean,
    rmsLevel: Float,
    onHoldStart: () -> Unit,
    onHoldRelease: () -> Unit
) {
    val infinite = rememberInfiniteTransition(label = "micPulse")
    val pulsePhase by infinite.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 1000, easing = FastOutSlowInEasing),
            repeatMode = RepeatMode.Restart
        ),
        label = "pulsePhase"
    )
    val smoothRms by animateFloatAsState(
        targetValue = if (listening) rmsLevel.coerceIn(0.15f, 1f) else 0f,
        animationSpec = tween(durationMillis = 90),
        label = "rms"
    )

    Box(
        modifier = Modifier
            .size(if (listening) 64.dp else 44.dp)
            .pointerInput(Unit) {
                detectTapGestures(
                    onPress = {
                        onHoldStart()
                        tryAwaitRelease()
                        onHoldRelease()
                    }
                )
            },
        contentAlignment = Alignment.Center
    ) {
        if (listening) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val baseR = size.minDimension * 0.30f
                val maxExtra = size.minDimension * 0.22f
                // Outer animated ring driven by live RMS + continuous Telegram-style wave
                val outerR = baseR + maxExtra * (0.4f + 0.6f * smoothRms) * (0.65f + 0.35f * pulsePhase)
                drawCircle(
                    color = UltimatoolColors.IndigoAccent.copy(alpha = 0.28f * (1f - pulsePhase * 0.5f)),
                    radius = outerR
                )
                // Inner voice-reactive halo
                val innerR = baseR + maxExtra * 0.55f * smoothRms
                drawCircle(
                    color = UltimatoolColors.RoseError.copy(alpha = 0.35f),
                    radius = innerR
                )
            }
        }
        Box(
            modifier = Modifier
                .size(if (listening) 44.dp else 38.dp)
                .clip(CircleShape)
                .background(if (listening) UltimatoolColors.RoseError else MaterialTheme.colorScheme.primary),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                Icons.Default.Mic,
                contentDescription = "Hold to Speak",
                tint = Color.White,
                modifier = Modifier.size(if (listening) 22.dp else 19.dp)
            )
        }
    }
}

@Composable
private fun LiveTurnActivityRow(statusText: String) {
    var elapsedSec by remember { mutableStateOf(0) }
    LaunchedEffect(Unit) {
        while (true) {
            kotlinx.coroutines.delay(1_000)
            elapsedSec++
        }
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.72f))
            .border(1.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        CircularProgressIndicator(
            modifier = Modifier.size(15.dp),
            strokeWidth = 2.dp,
            color = UltimatoolColors.IndigoSoft
        )
        Text(
            text = statusText,
            fontSize = 12.5.sp,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        Text(
            text = "${elapsedSec}s",
            fontSize = 11.sp,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

@Composable
private fun UserPromptCard(msg: UiChatMessage) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(12.dp))
            .padding(horizontal = 14.dp, vertical = 11.dp)
    ) {
        Text(
            text = msg.content,
            fontSize = 14.sp,
            lineHeight = 20.sp,
            color = MaterialTheme.colorScheme.onSurface
        )
    }
}

@Composable
private fun AssistantStreamItem(
    msg: UiChatMessage,
    liveThinking: Boolean = false,
    selected: Boolean = false,
    onCopy: (String) -> Unit = {},
    onExportMd: (String) -> Unit = {},
    onToggleSelect: () -> Unit = {}
) {
    val clipboard = LocalClipboardManager.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (selected) Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .border(1.dp, UltimatoolColors.EmeraldOk.copy(alpha = 0.65f), RoundedCornerShape(10.dp))
                    .padding(6.dp)
                else Modifier.padding(horizontal = 2.dp)
            ),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (msg.thinking.isNotBlank()) {
            DesktopThinkingBlock(thinking = msg.thinking, live = liveThinking)
        }

        if (msg.content.isNotBlank()) {
            MarkdownMessage(
                content = msg.content,
                isError = msg.isError,
                onCopyCode = { code -> clipboard.setText(AnnotatedString(code)) },
                mermaidRenderer = { src ->
                    MermaidVisualCard(
                        source = src,
                        onCopy = { code -> clipboard.setText(AnnotatedString(code)) }
                    )
                }
            )
            DesktopMessageActionBar(
                text = msg.content,
                selected = selected,
                usageSummary = msg.usageSummary,
                onCopy = onCopy,
                onExportMd = onExportMd,
                onToggleSelect = onToggleSelect
            )
        }
    }
}

@Composable
private fun ToolCallCardV2(msg: UiChatMessage) {
    var expanded by remember { mutableStateOf(true) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(
                1.dp,
                if (msg.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline,
                RoundedCornerShape(12.dp)
            )
            .clickable { expanded = !expanded }
            .padding(12.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(
                    Icons.Default.Terminal,
                    contentDescription = null,
                    modifier = Modifier.size(15.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Text(
                    text = msg.toolName ?: "shell",
                    fontSize = 12.5.sp,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.Medium
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = if (msg.isError) "Error" else "Done",
                    fontSize = 10.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = if (msg.isError) MaterialTheme.colorScheme.error else UltimatoolColors.EmeraldOk,
                    modifier = Modifier
                        .clip(RoundedCornerShape(999.dp))
                        .background(
                            (if (msg.isError) MaterialTheme.colorScheme.error else UltimatoolColors.EmeraldOk).copy(alpha = 0.14f)
                        )
                        .padding(horizontal = 8.dp, vertical = 2.dp)
                )
                Icon(
                    if (expanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                    contentDescription = null,
                    modifier = Modifier.size(16.dp)
                )
            }
        }
        if (expanded) {
            Spacer(Modifier.height(8.dp))
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(MaterialTheme.colorScheme.background)
                    .padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                msg.toolInput?.takeIf { it.isNotBlank() }?.let { inp ->
                    Text(
                        text = inp,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                Text(
                    text = msg.content.take(1800),
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurface
                )
            }
        }
    }
}

@Composable
private fun StripedEventRow(msg: UiChatMessage) {
    val stripeColor = if (msg.isError) MaterialTheme.colorScheme.error else UltimatoolColors.IndigoAccent
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp)),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(
            modifier = Modifier
                .width(4.dp)
                .height(36.dp)
                .background(stripeColor)
        )
        Text(
            text = msg.content,
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            color = if (msg.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp)
        )
    }
}
