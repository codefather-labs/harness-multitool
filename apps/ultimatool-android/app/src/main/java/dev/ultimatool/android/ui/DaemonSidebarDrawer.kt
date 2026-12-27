package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Article
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Computer
import androidx.compose.material.icons.filled.DarkMode
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material.icons.filled.LightMode
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.LocalSessionSummary
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.daemon.RemoteAgentSession

object SidebarFilter {
    fun filterLocalSessions(
        sessions: List<LocalSessionSummary>,
        query: String
    ): List<LocalSessionSummary> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return sessions
        return sessions.filter { it.title.lowercase().contains(q) || it.id.lowercase().contains(q) }
    }

    fun filterRemoteDaemons(
        daemons: List<DaemonTarget>,
        query: String
    ): List<DaemonTarget> {
        val remotes = daemons.filter { !it.isLocal }
        val q = query.trim().lowercase()
        if (q.isEmpty()) return remotes
        return remotes.mapNotNull { daemon ->
            val daemonMatches = daemon.name.lowercase().contains(q) || daemon.baseUrl.lowercase().contains(q)
            val matchingAgents = daemon.agents.filter { a ->
                (a.nick ?: "").lowercase().contains(q) ||
                    a.title.lowercase().contains(q) ||
                    (a.model ?: "").lowercase().contains(q)
            }
            when {
                daemonMatches -> daemon
                matchingAgents.isNotEmpty() -> daemon.copy(agents = matchingAgents)
                else -> null
            }
        }
    }
}

@Composable
fun DaemonSidebarDrawerContent(
    linuxDistroLabel: String,
    linuxStatus: String,
    localSessions: List<LocalSessionSummary>,
    activeLocalSessionId: String,
    daemons: List<DaemonTarget>,
    activeRemoteKey: String?, // "${daemon.id}:${agent.id}" or null when local
    darkTheme: Boolean,
    onNewLocalChat: () -> Unit,
    onSelectLocalSession: (String) -> Unit,
    onSelectRemoteAgent: (DaemonTarget, RemoteAgentSession) -> Unit,
    onRefreshRemote: (DaemonTarget) -> Unit,
    onOpenHarnessWorkspace: () -> Unit,
    onOpenDaemonsHub: () -> Unit,
    onOpenSettings: () -> Unit,
    onToggleTheme: () -> Unit
) {
    var query by remember { mutableStateOf("") }
    val filteredLocal = remember(localSessions, query) {
        SidebarFilter.filterLocalSessions(localSessions, query)
    }
    val filteredRemotes = remember(daemons, query) {
        SidebarFilter.filterRemoteDaemons(daemons, query)
    }

    Surface(
        color = MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier
            .fillMaxHeight()
            .fillMaxWidth(0.84f)
            .border(1.dp, MaterialTheme.colorScheme.outline)
    ) {
        Column(
            modifier = Modifier
                .fillMaxHeight()
                .statusBarsPadding()
                .navigationBarsPadding()
                .padding(horizontal = 14.dp, vertical = 14.dp)
        ) {
        // Brand Header
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            UltimatoolLogoMark(size = 30.dp)
            Text("Ultimatool", fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
            Text(
                text = "Android",
                fontSize = 10.5.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
                    .padding(horizontal = 6.dp, vertical = 2.dp)
            )
        }

        Spacer(Modifier.height(12.dp))

        // + New Chat button
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                .clickable(onClick = onNewLocalChat)
                .padding(vertical = 10.dp, horizontal = 12.dp),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text("New Chat", fontSize = 13.5.sp, fontWeight = FontWeight.Medium)
        }

        Spacer(Modifier.height(10.dp))

        // Search input
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            placeholder = { Text("Search chats & daemons…", fontSize = 12.5.sp) },
            leadingIcon = { Icon(Icons.Default.Search, contentDescription = null, modifier = Modifier.size(17.dp)) },
            singleLine = true,
            shape = RoundedCornerShape(10.dp),
            modifier = Modifier.fillMaxWidth()
        )

        Spacer(Modifier.height(12.dp))

        // Daemon-grouped conversation list
        LazyColumn(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            // Group 1: Local Linux Daemon
            item(key = "header-local") {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        Icon(
                            Icons.Default.PhoneAndroid,
                            contentDescription = null,
                            modifier = Modifier.size(13.dp),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        Text(
                            "LOCAL LINUX · THIS DEVICE",
                            fontSize = 10.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    StatusPill(
                        text = linuxDistroLabel,
                        dotColor = if (linuxStatus == "running") UltimatoolColors.EmeraldOk else UltimatoolColors.IndigoSoft
                    )
                }
            }

            if (filteredLocal.isEmpty()) {
                item(key = "local-default") {
                    SidebarChatRow(
                        title = "Local Linux Chat",
                        selected = activeRemoteKey == null,
                        running = false,
                        onClick = { onSelectLocalSession(activeLocalSessionId) }
                    )
                }
            } else {
                items(filteredLocal, key = { "local-${it.id}" }) { session ->
                    SidebarChatRow(
                        title = session.title,
                        selected = activeRemoteKey == null && session.id == activeLocalSessionId,
                        running = false,
                        onClick = { onSelectLocalSession(session.id) }
                    )
                }
            }

            // Remote Daemons (each grouped with its live sessions)
            filteredRemotes.forEach { daemon ->
                item(key = "header-${daemon.id}") {
                    Spacer(Modifier.height(6.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { onRefreshRemote(daemon) }
                            .padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(
                                Icons.Default.Computer,
                                contentDescription = null,
                                modifier = Modifier.size(13.dp),
                                tint = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            Text(
                                daemon.name.uppercase(),
                                fontSize = 10.5.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        StatusPill(
                            text = if (daemon.connected) "${daemon.agents.size} live" else "offline",
                            dotColor = if (daemon.connected) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.error
                        )
                    }
                }

                if (daemon.agents.isEmpty()) {
                    item(key = "empty-${daemon.id}") {
                        Text(
                            text = daemon.lastError ?: "Tap header to refresh sessions",
                            fontSize = 11.5.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 18.dp, top = 2.dp, bottom = 4.dp)
                        )
                    }
                } else {
                    items(daemon.agents, key = { "${daemon.id}:${it.id}" }) { agent ->
                        val key = "${daemon.id}:${agent.id}"
                        SidebarChatRow(
                            title = agent.nick ?: agent.title,
                            selected = activeRemoteKey == key,
                            isOpen = agent.open,
                            running = agent.running,
                            showOpenIndicator = true,
                            onClick = { onSelectRemoteAgent(daemon, agent) }
                        )
                    }
                }
            }

            // Harness Workspace quick links
            item(key = "workspace-links") {
                Spacer(Modifier.height(10.dp))
                HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                Spacer(Modifier.height(8.dp))
                Text(
                    "HARNESS WORKSPACE",
                    fontSize = 10.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 4.dp)
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onOpenHarnessWorkspace)
                        .padding(vertical = 8.dp, horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Icon(Icons.AutoMirrored.Filled.Article, contentDescription = null, modifier = Modifier.size(16.dp))
                    Text("Journal, Pipelines & Modes", fontSize = 13.sp)
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onOpenDaemonsHub)
                        .padding(vertical = 8.dp, horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Icon(Icons.Default.Hub, contentDescription = null, modifier = Modifier.size(16.dp))
                    Text("Manage Daemons Hub", fontSize = 13.sp)
                }
            }
        }

        Spacer(Modifier.height(8.dp))
        OutlinedButton(
            onClick = onOpenDaemonsHub,
            shape = RoundedCornerShape(10.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text("Connect Remote Daemon", fontSize = 13.sp)
        }

        Spacer(Modifier.height(8.dp))
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        Spacer(Modifier.height(6.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(onClick = onOpenSettings)
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Icon(Icons.Default.Settings, contentDescription = null, modifier = Modifier.size(16.dp))
                Text("Settings", fontSize = 12.5.sp)
            }
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(onClick = onToggleTheme)
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Icon(
                    if (darkTheme) Icons.Default.DarkMode else Icons.Default.LightMode,
                    contentDescription = null,
                    modifier = Modifier.size(16.dp)
                )
                Text(if (darkTheme) "Dark Mode" else "Light Mode", fontSize = 12.5.sp)
            }
        }
        }
    }
}

@Composable
private fun SidebarChatRow(
    title: String,
    selected: Boolean,
    isOpen: Boolean = true,
    running: Boolean = false,
    showOpenIndicator: Boolean = false,
    onClick: () -> Unit
) {
    val bg = if (selected) {
        MaterialTheme.colorScheme.primary.copy(alpha = 0.16f)
    } else {
        Color.Transparent
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(bg)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.weight(1f)
        ) {
            if (selected) {
                Box(
                    modifier = Modifier
                        .width(3.dp)
                        .height(16.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(MaterialTheme.colorScheme.primary)
                )
            }
            Icon(
                Icons.Default.Description,
                contentDescription = null,
                modifier = Modifier.size(15.dp),
                tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
            )
            Text(
                text = title,
                fontSize = 13.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = MaterialTheme.colorScheme.onSurface
            )
        }
        if (showOpenIndicator) {
            val dotColor = if (isOpen) UltimatoolColors.EmeraldOk else UltimatoolColors.RoseError
            val label = when {
                running -> "running"
                isOpen -> "open"
                else -> "closed"
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Box(
                    modifier = Modifier
                        .size(7.dp)
                        .clip(CircleShape)
                        .background(dotColor)
                )
                Text(label, fontSize = 10.5.sp, color = dotColor)
            }
        }
    }
}
