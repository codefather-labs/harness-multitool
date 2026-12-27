package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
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
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.harness.LocalJournalEntry

@Composable
fun HarnessWorkspaceScreen(
    pipelineMode: HarnessPipelineMode,
    entries: List<LocalJournalEntry>,
    darkTheme: Boolean,
    showDotGrid: Boolean,
    onOpenDrawer: () -> Unit,
    onSelectMode: (HarnessPipelineMode) -> Unit,
    onAddJournalEntry: (category: String, body: String, flags: List<String>) -> Unit,
    onCloseEntry: (Int) -> Unit
) {
    var draftBody by remember { mutableStateOf("") }
    var draftCategory by remember { mutableStateOf("decision") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .engineeringDotGrid(darkTheme = darkTheme, enabled = showDotGrid)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .border(0.5.dp, MaterialTheme.colorScheme.outline)
                .padding(horizontal = 8.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            IconButton(onClick = onOpenDrawer) {
                Icon(Icons.Default.Menu, contentDescription = "Open Sidebar")
            }
            Text("Harness Workspace", fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        }

        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Text(
                    "PIPELINE & EXECUTION MODE",
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    HarnessPipelineMode.entries.take(3).forEach { mode ->
                        FilterChip(
                            selected = pipelineMode == mode,
                            onClick = { onSelectMode(mode) },
                            label = { Text(mode.label, fontSize = 11.5.sp) }
                        )
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    HarnessPipelineMode.entries.drop(3).forEach { mode ->
                        FilterChip(
                            selected = pipelineMode == mode,
                            onClick = { onSelectMode(mode) },
                            label = { Text(mode.label, fontSize = 11.5.sp) }
                        )
                    }
                }
            }

            item {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(12.dp))
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text(
                        "ON-DEVICE PROJECT JOURNAL",
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("decision", "todo", "finding", "bug").forEach { cat ->
                            FilterChip(
                                selected = draftCategory == cat,
                                onClick = { draftCategory = cat },
                                label = { Text(cat, fontSize = 11.sp) }
                            )
                        }
                    }
                    OutlinedTextField(
                        value = draftBody,
                        onValueChange = { draftBody = it },
                        placeholder = { Text("Record a decision, todo, or finding…", fontSize = 13.sp) },
                        modifier = Modifier.fillMaxWidth()
                    )
                    Button(
                        onClick = {
                            if (draftBody.isNotBlank()) {
                                val flags = if (draftCategory == "todo") listOf("todo") else emptyList()
                                onAddJournalEntry(draftCategory, draftBody, flags)
                                draftBody = ""
                            }
                        },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Icon(Icons.Default.Add, contentDescription = null)
                        Text(" Save to Journal")
                    }
                }
            }

            items(entries, key = { it.id }) { entry ->
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant)
                        .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                        .padding(12.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            "#${entry.id} · ${entry.category.uppercase()}",
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = UltimatoolColors.IndigoSoft
                        )
                        if (entry.open) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.clickable { onCloseEntry(entry.id) }
                            ) {
                                Icon(Icons.Default.Check, contentDescription = "Close", tint = UltimatoolColors.EmeraldOk)
                                Text(" Close", fontSize = 11.sp, color = UltimatoolColors.EmeraldOk)
                            }
                        } else {
                            Text("closed", fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Spacer(Modifier.height(4.dp))
                    Text(entry.body, fontSize = 13.sp)
                    entry.resolution?.let { res ->
                        Spacer(Modifier.height(4.dp))
                        Text("Resolution: $res", fontSize = 11.5.sp, color = UltimatoolColors.EmeraldOk)
                    }
                }
            }
        }
    }
}
