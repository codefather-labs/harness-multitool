package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.PendingToolApproval
import dev.ultimatool.android.agent.UiChatMessage
import dev.ultimatool.android.voice.VoiceInputState

@Composable
fun ChatScreen(
    activeTargetLabel: String,
    activeSubtitle: String,
    messages: List<UiChatMessage>,
    running: Boolean,
    statusText: String,
    pendingApproval: PendingToolApproval?,
    voiceState: VoiceInputState,
    onNewChat: () -> Unit,
    onSwitchDaemon: () -> Unit,
    onSendText: (String) -> Unit,
    onResolveApproval: (Boolean) -> Unit,
    onVoiceHoldStart: () -> Unit,
    onVoiceHoldRelease: () -> Unit
) {
    var draft by remember { mutableStateOf("") }
    val listState = rememberLazyListState()

    LaunchedEffect(messages.size) {
        if (messages.isNotEmpty()) {
            listState.animateScrollToItem(messages.lastIndex)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
    ) {
        // Telegram-style top header with daemon switcher pill
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 14.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(
                modifier = Modifier
                    .weight(1f)
                    .clickable(onClick = onSwitchDaemon)
            ) {
                Text(activeTargetLabel, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                Text(
                    if (running) statusText else activeSubtitle,
                    fontSize = 11.5.sp,
                    color = if (running) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            IconButton(onClick = onNewChat) {
                Icon(Icons.Default.Add, contentDescription = "New Chat")
            }
        }

        // Chat transcript
        LazyColumn(
            state = listState,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            if (messages.isEmpty()) {
                item {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 48.dp, start = 16.dp, end = 16.dp),
                        horizontalAlignment = Alignment.CenterHorizontally
                    ) {
                        Text("Harness Ultimatool Android", fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.height(6.dp))
                        Text(
                            "Hold the microphone button to speak (native Android STT) or type a message. " +
                                "Agent tools run directly inside the embedded Linux 7.3+ kernel or on any connected remote daemon.",
                            fontSize = 13.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }
            items(messages, key = { it.id }) { msg ->
                when (msg.role) {
                    "user" -> UserBubble(msg)
                    "tool" -> ToolCallCard(msg)
                    else -> AssistantBubble(msg)
                }
            }
        }

        // Zero Trust Tool Approval card
        if (pendingApproval != null) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(1.dp, UltimatoolColors.IndigoAccent)
                    .padding(12.dp)
            ) {
                Text(
                    "Tool Approval Required: ${pendingApproval.call.name}",
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 13.sp,
                    color = UltimatoolColors.IndigoSoft
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    pendingApproval.call.arguments.toString(),
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurface
                )
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { onResolveApproval(true) },
                        colors = ButtonDefaults.buttonColors(containerColor = UltimatoolColors.EmeraldOk)
                    ) {
                        Icon(Icons.Default.Check, contentDescription = null, modifier = Modifier.size(16.dp))
                        Text(" Allow")
                    }
                    OutlinedButton(onClick = { onResolveApproval(false) }) {
                        Icon(Icons.Default.Close, contentDescription = null, modifier = Modifier.size(16.dp))
                        Text(" Deny")
                    }
                }
            }
        }

        // Live Speech-to-Text preview bar while holding mic
        if (voiceState.listening || voiceState.partialText.isNotBlank() || voiceState.error != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = when {
                        voiceState.error != null -> "STT: ${voiceState.error}"
                        voiceState.partialText.isNotBlank() -> "🎙 ${voiceState.partialText}"
                        else -> "🎙 Listening… release to send"
                    },
                    fontSize = 12.5.sp,
                    color = if (voiceState.error != null) MaterialTheme.colorScheme.error else UltimatoolColors.IndigoSoft
                )
            }
        }

        // Telegram-style bottom composer with Keyboard input + Hold-to-Speak Mic button
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            OutlinedTextField(
                value = draft,
                onValueChange = { draft = it },
                placeholder = { Text("Message or hold mic…", fontSize = 13.5.sp) },
                modifier = Modifier.weight(1f),
                maxLines = 4
            )
            if (draft.isNotBlank()) {
                Box(
                    modifier = Modifier
                        .size(46.dp)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.primary)
                        .clickable(enabled = !running) {
                            val toSend = draft.trim()
                            if (toSend.isNotEmpty()) {
                                draft = ""
                                onSendText(toSend)
                            }
                        },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Send", tint = Color.White)
                }
            } else {
                // Hold-to-Speak Microphone Button (Telegram-style)
                Box(
                    modifier = Modifier
                        .size(if (voiceState.listening) 54.dp else 46.dp)
                        .clip(CircleShape)
                        .background(
                            if (voiceState.listening) UltimatoolColors.RoseError else MaterialTheme.colorScheme.primary
                        )
                        .pointerInput(Unit) {
                            detectTapGestures(
                                onPress = {
                                    onVoiceHoldStart()
                                    tryAwaitRelease()
                                    onVoiceHoldRelease()
                                }
                            )
                        },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(Icons.Default.Mic, contentDescription = "Hold to Speak", tint = Color.White)
                }
            }
        }
    }
}

@Composable
private fun UserBubble(msg: UiChatMessage) {
    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        Column(
            modifier = Modifier
                .widthIn(max = 300.dp)
                .clip(RoundedCornerShape(16.dp, 16.dp, 4.dp, 16.dp))
                .background(MaterialTheme.colorScheme.primary)
                .padding(horizontal = 13.dp, vertical = 9.dp)
        ) {
            Text(msg.content, color = Color.White, fontSize = 14.sp)
        }
    }
}

@Composable
private fun AssistantBubble(msg: UiChatMessage) {
    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Start) {
        Column(
            modifier = Modifier
                .widthIn(max = 320.dp)
                .clip(RoundedCornerShape(16.dp, 16.dp, 16.dp, 4.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(16.dp, 16.dp, 16.dp, 4.dp))
                .padding(horizontal = 13.dp, vertical = 9.dp)
        ) {
            if (msg.thinking.isNotBlank()) {
                var showThinking by remember { mutableStateOf(false) }
                Text(
                    if (showThinking) "▾ Thought process" else "▸ Thought process",
                    fontSize = 11.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.clickable { showThinking = !showThinking }
                )
                if (showThinking) {
                    Text(
                        msg.thinking,
                        fontSize = 11.5.sp,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 4.dp, bottom = 6.dp)
                    )
                }
            }
            Text(
                msg.content,
                color = if (msg.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                fontSize = 14.sp
            )
        }
    }
}

@Composable
private fun ToolCallCard(msg: UiChatMessage) {
    var expanded by remember { mutableStateOf(false) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.surface)
            .border(
                1.dp,
                if (msg.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline,
                RoundedCornerShape(10.dp)
            )
            .clickable { expanded = !expanded }
            .padding(10.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    Icons.Default.Terminal,
                    contentDescription = null,
                    modifier = Modifier.size(15.dp),
                    tint = if (msg.isError) MaterialTheme.colorScheme.error else UltimatoolColors.EmeraldOk
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    "Linux · ${msg.toolName ?: "tool"}",
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                    fontFamily = FontFamily.Monospace
                )
            }
            Icon(
                if (expanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                contentDescription = null,
                modifier = Modifier.size(16.dp)
            )
        }
        if (expanded) {
            msg.toolInput?.let { inp ->
                Spacer(Modifier.height(6.dp))
                Text(
                    "IN: $inp",
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Spacer(Modifier.height(4.dp))
            Text(
                msg.content.take(2000),
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurface
            )
        }
    }
}
