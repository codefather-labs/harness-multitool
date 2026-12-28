package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.MapPreviewNode
import dev.ultimatool.android.harness.FlowchartStep
import dev.ultimatool.android.harness.KnowledgeNode
import dev.ultimatool.android.harness.LocalJournalEntry

private enum class WorkspaceTab(val label: String) {
    JOURNAL("Journal"),
    KNOWLEDGE_GRAPH("Knowledge Graph"),
    FLOWCHARTS("Flowcharts")
}

@Composable
fun HarnessWorkspaceScreen(
    scopeLabel: String,
    entries: List<LocalJournalEntry>,
    knowledgeNodes: List<KnowledgeNode>,
    flowchartSteps: List<FlowchartStep>,
    darkTheme: Boolean,
    showDotGrid: Boolean,
    onOpenDrawer: () -> Unit,
    onAddJournalEntry: (category: String, body: String, flags: List<String>) -> Unit,
    onCloseEntry: (Int) -> Unit,
    onAddKnowledgeNode: (kind: String, title: String, detail: String) -> Unit,
    onAddFlowchartStep: (title: String) -> Unit,
    onCycleFlowchartStepStatus: (id: Int, nextStatus: String) -> Unit
) {
    var activeTab by remember { mutableStateOf(WorkspaceTab.JOURNAL) }
    var draftBody by remember { mutableStateOf("") }
    var draftCategory by remember { mutableStateOf("decision") }
    var nodeKind by remember { mutableStateOf("fact") }
    var nodeTitle by remember { mutableStateOf("") }
    var nodeDetail by remember { mutableStateOf("") }
    var stepTitle by remember { mutableStateOf("") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .engineeringDotGrid(darkTheme = darkTheme, enabled = showDotGrid)
    ) {
        // Top header with active project / conversation context pill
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
            Column(modifier = Modifier.weight(1f)) {
                Text("Journal, Graph & Flowcharts", fontSize = 15.5.sp, fontWeight = FontWeight.SemiBold)
                Text(
                    text = "Scope: $scopeLabel",
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = MaterialTheme.colorScheme.primary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }

        // 3 focused per-conversation / per-project tabs
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 14.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            WorkspaceTab.entries.forEach { tab ->
                val count = when (tab) {
                    WorkspaceTab.JOURNAL -> entries.size
                    WorkspaceTab.KNOWLEDGE_GRAPH -> knowledgeNodes.size
                    WorkspaceTab.FLOWCHARTS -> flowchartSteps.size
                }
                FilterChip(
                    selected = activeTab == tab,
                    onClick = { activeTab = tab },
                    label = { Text("${tab.label} ($count)", fontSize = 12.sp) }
                )
            }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)

        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            when (activeTab) {
                WorkspaceTab.JOURNAL -> {
                    item(key = "journal-composer") {
                        WorkspaceCard(title = "PROJECT JOURNAL · $scopeLabel") {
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
                                placeholder = { Text("Record a decision, todo, or finding for this conversation…", fontSize = 13.sp) },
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

                    if (entries.isEmpty()) {
                        item(key = "journal-empty") {
                            EmptyScopeHint("No journal entries for \"$scopeLabel\" yet.")
                        }
                    } else {
                        items(entries, key = { "entry-${it.id}" }) { entry ->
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

                WorkspaceTab.KNOWLEDGE_GRAPH -> {
                    item(key = "graph-composer") {
                        WorkspaceCard(title = "KNOWLEDGE GRAPH · $scopeLabel") {
                            Row(
                                modifier = Modifier.horizontalScroll(rememberScrollState()),
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                listOf("fact", "decision", "question", "goal", "hypothesis").forEach { k ->
                                    FilterChip(
                                        selected = nodeKind == k,
                                        onClick = { nodeKind = k },
                                        label = { Text(k, fontSize = 11.sp) }
                                    )
                                }
                            }
                            OutlinedTextField(
                                value = nodeTitle,
                                onValueChange = { nodeTitle = it },
                                placeholder = { Text("Node title (e.g. Auth flow, API contract…)", fontSize = 13.sp) },
                                modifier = Modifier.fillMaxWidth(),
                                singleLine = true
                            )
                            OutlinedTextField(
                                value = nodeDetail,
                                onValueChange = { nodeDetail = it },
                                placeholder = { Text("Optional details / why…", fontSize = 13.sp) },
                                modifier = Modifier.fillMaxWidth()
                            )
                            Button(
                                onClick = {
                                    if (nodeTitle.isNotBlank()) {
                                        onAddKnowledgeNode(nodeKind, nodeTitle, nodeDetail)
                                        nodeTitle = ""
                                        nodeDetail = ""
                                    }
                                },
                                shape = RoundedCornerShape(8.dp)
                            ) {
                                Icon(Icons.Default.Add, contentDescription = null)
                                Text(" Add Graph Node")
                            }
                        }
                    }

                    if (knowledgeNodes.isEmpty()) {
                        item(key = "graph-empty") {
                            EmptyScopeHint("No Knowledge Graph nodes for \"$scopeLabel\" yet.")
                        }
                    } else {
                        item(key = "graph-visual-canvas") {
                            val previewNodes = buildList {
                                add(MapPreviewNode(id = 0L, kind = "topic", text = scopeLabel.substringAfter("·").trim().ifBlank { "Workspace" }, state = "open"))
                                knowledgeNodes.forEach { n ->
                                    add(MapPreviewNode(id = n.id.toLong(), kind = n.kind, text = n.title, state = "open"))
                                }
                            }
                            WorkspaceCard(title = "VISUAL MIND MAP CANVAS") {
                                VisualMindMapCanvas(
                                    title = scopeLabel,
                                    nodes = previewNodes,
                                    rootId = 0L
                                )
                            }
                        }
                        items(knowledgeNodes, key = { "node-${it.id}" }) { node ->
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(MaterialTheme.colorScheme.surfaceVariant)
                                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                                    .padding(12.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                Text(
                                    "#${node.id} · ${node.kind.uppercase()}",
                                    fontSize = 11.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = UltimatoolColors.IndigoSoft
                                )
                                Text(node.title, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
                                if (node.detail.isNotBlank()) {
                                    Text(
                                        node.detail,
                                        fontSize = 12.sp,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant
                                    )
                                }
                            }
                        }
                    }
                }

                WorkspaceTab.FLOWCHARTS -> {
                    item(key = "flowchart-composer") {
                        WorkspaceCard(title = "FLOWCHART · $scopeLabel") {
                            OutlinedTextField(
                                value = stepTitle,
                                onValueChange = { stepTitle = it },
                                placeholder = { Text("Add flowchart step (e.g. Parse QR -> Pair Daemon…)", fontSize = 13.sp) },
                                modifier = Modifier.fillMaxWidth(),
                                singleLine = true
                            )
                            Button(
                                onClick = {
                                    if (stepTitle.isNotBlank()) {
                                        onAddFlowchartStep(stepTitle)
                                        stepTitle = ""
                                    }
                                },
                                shape = RoundedCornerShape(8.dp)
                            ) {
                                Icon(Icons.Default.Add, contentDescription = null)
                                Text(" Add Step")
                            }
                        }
                    }

                    if (flowchartSteps.isEmpty()) {
                        item(key = "flowchart-empty") {
                            EmptyScopeHint("No flowchart steps for \"$scopeLabel\" yet.")
                        }
                    } else {
                        item(key = "flowchart-visual-canvas") {
                            val fcNodes = buildList {
                                add(MapPreviewNode(id = -1L, kind = "start", text = "Start", state = "done"))
                                flowchartSteps.forEach { s ->
                                    add(MapPreviewNode(id = s.id.toLong(), kind = "process", text = s.title, state = s.status))
                                }
                                val allDone = flowchartSteps.all { it.status == "done" }
                                add(MapPreviewNode(id = -2L, kind = "end", text = "Done", state = if (allDone) "done" else "open"))
                            }
                            WorkspaceCard(title = "VISUAL FLOWCHART CANVAS (TAP STEP TO CYCLE)") {
                                VisualFlowchartCanvas(
                                    nodes = fcNodes,
                                    onNodeTap = { tapped ->
                                        val step = flowchartSteps.firstOrNull { it.id.toLong() == tapped.id }
                                        if (step != null) {
                                            val nextStatus = when (step.status) {
                                                "open" -> "done"
                                                "done" -> "dropped"
                                                else -> "open"
                                            }
                                            onCycleFlowchartStepStatus(step.id, nextStatus)
                                        }
                                    }
                                )
                            }
                        }
                        items(flowchartSteps, key = { "step-${it.id}" }) { step ->
                            val nextStatus = when (step.status) {
                                "open" -> "done"
                                "done" -> "dropped"
                                else -> "open"
                            }
                            val dotColor = when (step.status) {
                                "done" -> UltimatoolColors.EmeraldOk
                                "dropped" -> MaterialTheme.colorScheme.error
                                else -> UltimatoolColors.IndigoSoft
                            }
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(MaterialTheme.colorScheme.surfaceVariant)
                                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                                    .clickable { onCycleFlowchartStepStatus(step.id, nextStatus) }
                                    .padding(12.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                                    Text(
                                        "STEP #${step.id}",
                                        fontSize = 10.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant
                                    )
                                    Text(step.title, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                }
                                StatusPill(text = step.status, dotColor = dotColor)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun WorkspaceCard(
    title: String,
    content: @Composable () -> Unit
) {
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
            title,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        content()
    }
}

@Composable
private fun EmptyScopeHint(text: String) {
    Text(
        text = text,
        fontSize = 12.5.sp,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp)
    )
}
