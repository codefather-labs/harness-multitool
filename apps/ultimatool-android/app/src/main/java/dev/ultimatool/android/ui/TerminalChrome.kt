package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.OpenInBrowser
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.linux.ExtraKey
import dev.ultimatool.android.linux.ExtraKeysEncoder

@Composable
fun TerminalTopBar(
    status: String,
    distroId: String,
    downloadNotice: String?,
    onOpenDrawer: () -> Unit,
    onBootAlpine: () -> Unit,
    onBootDebian: () -> Unit,
    onInstallDevTools: () -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .border(0.5.dp, MaterialTheme.colorScheme.outline)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                IconButton(onClick = onOpenDrawer) {
                    Icon(Icons.Default.Menu, contentDescription = "Open Sidebar")
                }
                Text("Embedded Linux", fontSize = 15.5.sp, fontWeight = FontWeight.SemiBold)
            }
            StatusPill(
                text = downloadNotice ?: "Linux 7.3 $status",
                dotColor = if (status == "running") UltimatoolColors.EmeraldOk else UltimatoolColors.IndigoSoft
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 10.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            FilterChip(
                selected = distroId == "debian",
                onClick = onBootDebian,
                label = { Text("Debian 13", fontSize = 11.5.sp) }
            )
            FilterChip(
                selected = distroId == "alpine",
                onClick = onBootAlpine,
                label = { Text("Alpine 3.24", fontSize = 11.5.sp) }
            )
            FilterChip(
                selected = false,
                onClick = onInstallDevTools,
                label = { Text("+Base Pkgs", fontSize = 11.5.sp) }
            )
        }
    }
}

@Composable
fun TerminalDetectedLinkBar(
    url: String,
    onOpen: () -> Unit,
    onCopy: () -> Unit,
    onDismiss: () -> Unit
) {
    var copied by remember(url) { mutableStateOf(false) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.28f))
            .border(0.5.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f))
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Icon(
            Icons.Default.Link,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary
        )
        Text(
            text = url,
            fontSize = 11.5.sp,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .weight(1f)
                .clickable(onClick = onOpen)
        )
        Text(
            text = if (copied) "Copied" else "Copy",
            fontSize = 11.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            softWrap = false,
            modifier = Modifier
                .clip(RoundedCornerShape(6.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
                .clickable {
                    onCopy()
                    copied = true
                }
                .padding(horizontal = 8.dp, vertical = 5.dp)
        )
        Text(
            text = "Open in Chrome",
            fontSize = 11.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onPrimary,
            maxLines = 1,
            softWrap = false,
            modifier = Modifier
                .clip(RoundedCornerShape(6.dp))
                .background(MaterialTheme.colorScheme.primary)
                .clickable(onClick = onOpen)
                .padding(horizontal = 10.dp, vertical = 5.dp)
        )
        IconButton(onClick = onDismiss) {
            Icon(Icons.Default.Close, contentDescription = "Dismiss link")
        }
    }
}

@Composable
fun TerminalExtraKeysBar(
    onSendSequence: (String) -> Unit,
    readClipboard: () -> String = { "" }
) {
    var ctrlActive by remember { mutableStateOf(false) }
    var altActive by remember { mutableStateOf(false) }
    var showInputDialog by remember { mutableStateOf(false) }
    var inputDraft by remember { mutableStateOf("") }

    if (showInputDialog) {
        AlertDialog(
            onDismissRequest = { showInputDialog = false },
            title = { Text("Paste / Send to Terminal", fontSize = 16.sp, fontWeight = FontWeight.SemiBold) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = inputDraft,
                        onValueChange = { inputDraft = it },
                        label = { Text("Code, URL or command") },
                        placeholder = { Text("Paste OAuth code or type command…") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 2,
                        maxLines = 5
                    )
                    OutlinedButton(
                        onClick = {
                            val clip = readClipboard()
                            if (clip.isNotEmpty()) inputDraft = clip
                        },
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Text("Load from Clipboard", fontSize = 12.sp)
                    }
                }
            },
            dismissButton = {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton(onClick = { showInputDialog = false }) {
                        Text("Cancel")
                    }
                    TextButton(
                        onClick = {
                            if (inputDraft.isNotEmpty()) {
                                onSendSequence(inputDraft)
                                inputDraft = ""
                            }
                            showInputDialog = false
                        }
                    ) {
                        Text("Send")
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        if (inputDraft.isNotEmpty()) {
                            onSendSequence(inputDraft.trimEnd('\r', '\n') + "\r")
                            inputDraft = ""
                        }
                        showInputDialog = false
                    },
                    shape = RoundedCornerShape(8.dp)
                ) {
                    Text("Send + Enter")
                }
            }
        )
    }

    val handleKeyClick: (ExtraKey) -> Unit = { key ->
        when (key) {
            ExtraKey.CTRL -> ctrlActive = !ctrlActive
            ExtraKey.ALT -> altActive = !altActive
            else -> {
                val seq = ExtraKeysEncoder.encodeKey(key, ctrlActive, altActive)
                if (seq.isNotEmpty()) onSendSequence(seq)
                ctrlActive = false
                altActive = false
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .border(0.5.dp, MaterialTheme.colorScheme.outline)
            .padding(vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        // Row 1: PASTE (direct clipboard paste) + ENTER, Backspace, Space, ^C, ^D, ESC, TAB + INPUT modal
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            Text(
                text = "PASTE",
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onPrimary,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .background(MaterialTheme.colorScheme.primary)
                    .clickable {
                        val clip = readClipboard()
                        if (clip.isNotEmpty()) {
                            onSendSequence(clip)
                        } else {
                            inputDraft = ""
                            showInputDialog = true
                        }
                    }
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            )
            ExtraKeysEncoder.PRIMARY_ROW.forEach { key ->
                ExtraKeyChip(
                    key = key,
                    highlighted = false,
                    onClick = { handleKeyClick(key) }
                )
            }
            Text(
                text = "INPUT",
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
                    .clickable {
                        inputDraft = readClipboard()
                        showInputDialog = true
                    }
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            )
        }

        // Row 2: Arrows, Home/End, CTRL/ALT, and shell symbols
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            ExtraKeysEncoder.SECONDARY_ROW.forEach { key ->
                val highlighted = (key == ExtraKey.CTRL && ctrlActive) || (key == ExtraKey.ALT && altActive)
                ExtraKeyChip(
                    key = key,
                    highlighted = highlighted,
                    onClick = { handleKeyClick(key) }
                )
            }
        }
    }
}

@Composable
private fun ExtraKeyChip(
    key: ExtraKey,
    highlighted: Boolean,
    onClick: () -> Unit
) {
    Text(
        text = key.label,
        fontSize = 12.sp,
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Medium,
        color = if (highlighted) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface,
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(
                if (highlighted) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant
            )
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp)
    )
}
