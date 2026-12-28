package dev.ultimatool.android.ui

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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.AdapterAuthStatus
import dev.ultimatool.android.agent.LinuxToolExecutor
import dev.ultimatool.android.agent.LocalSessionSummary
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.RustAuthorizedAdapter
import dev.ultimatool.android.agent.RustBridgeStatus
import dev.ultimatool.android.agent.RustHookItem
import dev.ultimatool.android.agent.RustProjectCallback
import dev.ultimatool.android.agent.RustProtocolItem
import dev.ultimatool.android.agent.RustRouterRule
import dev.ultimatool.android.agent.RustSettingsSnapshot
import dev.ultimatool.android.agent.RustTunnelState
import dev.ultimatool.android.agent.ToolApprovalPolicy
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.harness.ZeroTrustMode
import dev.ultimatool.android.harness.ZeroTrustOnDanger
import org.json.JSONArray
import org.json.JSONObject

data class RustSettingsActions(
    val onSaveDefaults: (JSONObject) -> Unit = {},
    val onSaveCommsAdmin: (JSONObject) -> Unit = {},
    val onSyncMcp: () -> Unit = {},
    val onSaveRouterRules: (List<RustRouterRule>) -> Unit = {},
    val onTunnelAction: (String) -> Unit = {},
    val onReloadCallbacks: () -> Unit = {},
    val onToggleCallback: (name: String, on: Boolean, approve: Boolean) -> Unit = { _, _, _ -> },
    val onTelegramStepDown: () -> Unit = {},
    val onManageProfile: (action: String, name: String) -> Unit = { _, _ -> },
    val onCreateHook: (name: String, event: String, scope: String, text: String) -> Unit = { _, _, _, _ -> },
    val onDeleteHook: (name: String, scope: String) -> Unit = { _, _ -> },
    val onMigrateJournal: (adapter: String, url: String, db: String, user: String, pass: String) -> Unit = { _, _, _, _, _ -> },
    val onOpenChatSession: (sessionId: String) -> Unit = {},
    val onExportChatZip: (sessionId: String) -> Unit = {},
    val onDeleteChatSession: (sessionId: String) -> Unit = {},
    val onStopMonitor: (id: String) -> Unit = {},
    val onManageTeam: (action: String, name: String?, admin: Boolean, remote: String?) -> Unit = { _, _, _, _ -> }
)

private enum class SettingsGroup(val label: String) {
    CORE("CORE"),
    INTERFACE("INTERFACE"),
    WORKSPACE("WORKSPACE")
}

/**
 * Exact 19-tab Multitool / Desktop Ultimatool Settings parity
 * (mirrors apps/ultimatool/src/components/SettingsCenter.tsx).
 */
private enum class SettingsTab(
    val group: SettingsGroup,
    val label: String
) {
    // CORE (5)
    PROVIDER(SettingsGroup.CORE, "Provider"),
    TOOLS(SettingsGroup.CORE, "Tools"),
    POLICY(SettingsGroup.CORE, "Policy"),
    MEMORY(SettingsGroup.CORE, "Memory"),
    ROUTER(SettingsGroup.CORE, "Router"),
    // INTERFACE (5)
    FRONTEND(SettingsGroup.INTERFACE, "Frontend"),
    CALLBACKS(SettingsGroup.INTERFACE, "Callbacks"),
    TELEGRAM(SettingsGroup.INTERFACE, "Telegram"),
    VOICE(SettingsGroup.INTERFACE, "Voice"),
    MOBILE_QR(SettingsGroup.INTERFACE, "Mobile QR"),
    // WORKSPACE (9)
    PROFILES(SettingsGroup.WORKSPACE, "Profiles"),
    THEME(SettingsGroup.WORKSPACE, "Theme"),
    BEHAVIOUR(SettingsGroup.WORKSPACE, "Behaviour"),
    PROTOCOLS(SettingsGroup.WORKSPACE, "Protocols"),
    JOURNAL(SettingsGroup.WORKSPACE, "Journal"),
    CHATS(SettingsGroup.WORKSPACE, "Chats"),
    GAMES(SettingsGroup.WORKSPACE, "Games"),
    PIPELINES(SettingsGroup.WORKSPACE, "Pipelines"),
    TEAM(SettingsGroup.WORKSPACE, "Team");

    companion object {
        fun forGroup(group: SettingsGroup): List<SettingsTab> =
            entries.filter { it.group == group }
    }
}

@Composable
fun SettingsScreen(
    settings: AppSettings,
    daemons: List<DaemonTarget>,
    adapterAuth: AdapterAuthStatus?,
    installingProviderId: String? = null,
    cliProvisioningStatus: String? = null,
    rustBridgeStatus: RustBridgeStatus = RustBridgeStatus(),
    rustAuthorizedAdapters: List<RustAuthorizedAdapter> = emptyList(),
    rustHooks: List<RustHookItem> = emptyList(),
    rustProtocols: List<RustProtocolItem> = emptyList(),
    rustSnapshot: RustSettingsSnapshot = RustSettingsSnapshot(),
    rustRouterRules: List<RustRouterRule> = emptyList(),
    rustProjectCallbacks: List<RustProjectCallback> = emptyList(),
    rustTunnelState: RustTunnelState = RustTunnelState(),
    localSessions: List<LocalSessionSummary> = emptyList(),
    rustActions: RustSettingsActions = RustSettingsActions(),
    onToggleRustHook: (name: String, scope: String, enabled: Boolean) -> Unit = { _, _, _ -> },
    onRefreshAdapterAuth: () -> Unit,
    onOpenDrawer: () -> Unit,
    onOpenDaemonsHub: () -> Unit,
    onScanQr: () -> Unit,
    onRunInTerminal: (String) -> Unit,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var activeGroup by remember { mutableStateOf(SettingsGroup.CORE) }
    var activeTab by remember { mutableStateOf(SettingsTab.PROVIDER) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
    ) {
        // Top header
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
            Text("Settings", fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
            Text(
                text = activeTab.label,
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
                    .padding(horizontal = 7.dp, vertical = 2.dp)
            )
            if (rustBridgeStatus.isReady) {
                StatusPill(
                    text = "Rust ${rustBridgeStatus.version ?: "live"}",
                    dotColor = UltimatoolColors.EmeraldOk
                )
            } else if (rustBridgeStatus.state == "installing" || rustBridgeStatus.state == "starting") {
                StatusPill(
                    text = rustBridgeStatus.state,
                    dotColor = UltimatoolColors.IndigoSoft
                )
            }
        }

        // Row 1: Group selector (CORE | INTERFACE | WORKSPACE)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 14.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            SettingsGroup.entries.forEach { group ->
                val count = SettingsTab.forGroup(group).size
                FilterChip(
                    selected = activeGroup == group,
                    onClick = {
                        activeGroup = group
                        if (activeTab.group != group) {
                            activeTab = SettingsTab.forGroup(group).first()
                        }
                    },
                    label = {
                        Text(
                            "${group.label} ($count)",
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                )
            }
        }

        // Row 2: Horizontal scrollable sub-tab strip for the 19 individual Multitool tabs
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .horizontalScroll(rememberScrollState())
                .padding(start = 14.dp, end = 14.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            SettingsTab.forGroup(activeGroup).forEach { tab ->
                FilterChip(
                    selected = activeTab == tab,
                    onClick = { activeTab = tab },
                    label = { Text(tab.label, fontSize = 12.sp) }
                )
            }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)

        // Active Tab Body
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            when (activeTab) {
                // CORE (5)
                SettingsTab.PROVIDER -> ProviderTab(
                    settings = settings,
                    adapterAuth = adapterAuth,
                    installingProviderId = installingProviderId,
                    cliProvisioningStatus = cliProvisioningStatus,
                    rustAuthorizedAdapters = rustAuthorizedAdapters,
                    onRefreshAdapterAuth = onRefreshAdapterAuth,
                    onRunInTerminal = onRunInTerminal,
                    onUpdate = onUpdate
                )
                SettingsTab.TOOLS -> ToolsTab(settings, rustSnapshot, rustActions, onUpdate)
                SettingsTab.POLICY -> PolicyTab(settings, rustSnapshot, rustActions, onUpdate)
                SettingsTab.MEMORY -> MemoryTab(settings, rustSnapshot, rustActions, onUpdate)
                SettingsTab.ROUTER -> RouterTab(rustSnapshot, rustRouterRules, rustActions)
                // INTERFACE (5)
                SettingsTab.FRONTEND -> FrontendTab(settings, rustTunnelState, rustActions, onUpdate)
                SettingsTab.CALLBACKS -> CallbacksTab(settings, rustSnapshot, rustProjectCallbacks, rustActions, onUpdate)
                SettingsTab.TELEGRAM -> TelegramTab(rustSnapshot, rustActions)
                SettingsTab.VOICE -> VoiceTab(settings, rustSnapshot, rustActions, onUpdate)
                SettingsTab.MOBILE_QR -> MobileQrTab(daemons, onScanQr, onOpenDaemonsHub)
                // WORKSPACE (9)
                SettingsTab.PROFILES -> ProfilesTab(settings, rustSnapshot, rustActions, onUpdate)
                SettingsTab.THEME -> ThemeTab(settings, onUpdate)
                SettingsTab.BEHAVIOUR -> BehaviourTab(settings, rustSnapshot, rustHooks, onToggleRustHook, rustActions, onUpdate)
                SettingsTab.PROTOCOLS -> ProtocolsTab(
                    rustHooks = rustHooks,
                    rustProtocols = rustProtocols,
                    onToggleRustHook = onToggleRustHook,
                    actions = rustActions
                )
                SettingsTab.JOURNAL -> JournalSettingsTab(rustSnapshot, rustActions)
                SettingsTab.CHATS -> ChatsSettingsTab(settings, rustSnapshot, localSessions, rustActions, onUpdate)
                SettingsTab.GAMES -> GamesTab(rustSnapshot, rustActions)
                SettingsTab.PIPELINES -> PipelinesTab(rustSnapshot, rustActions)
                SettingsTab.TEAM -> TeamTab(rustSnapshot, rustActions, daemons, onOpenDaemonsHub)
            }
            Spacer(Modifier.height(20.dp))
        }
    }
}

// ── CORE (5) ────────────────────────────────────────────────────────────────

@Composable
private fun ProviderTab(
    settings: AppSettings,
    adapterAuth: AdapterAuthStatus?,
    installingProviderId: String?,
    cliProvisioningStatus: String?,
    rustAuthorizedAdapters: List<RustAuthorizedAdapter>,
    onRefreshAdapterAuth: () -> Unit,
    onRunInTerminal: (String) -> Unit,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "DIRECT HTTP APIS") {
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            ProviderKind.DIRECT_APIS.forEach { kind ->
                FilterChip(
                    selected = settings.providerKind == kind,
                    onClick = {
                        onUpdate {
                            it.copy(
                                providerKind = kind,
                                baseUrl = kind.defaultBaseUrl,
                                model = kind.defaultModel
                            )
                        }
                    },
                    label = { Text(kind.label, fontSize = 11.5.sp) }
                )
            }
        }
        Spacer(Modifier.height(4.dp))
        Text(
            "EMBEDDED LINUX CLI ADAPTERS (LINUX 7.3+)",
            fontSize = 10.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            ProviderKind.LINUX_DELEGATES.forEach { kind ->
                FilterChip(
                    selected = settings.providerKind == kind,
                    onClick = {
                        onUpdate {
                            it.copy(
                                providerKind = kind,
                                baseUrl = kind.defaultBaseUrl,
                                model = kind.defaultModel
                            )
                        }
                    },
                    label = { Text(kind.label, fontSize = 11.5.sp) }
                )
            }
        }

        if (!settings.providerKind.isLinuxDelegate) {
            OutlinedTextField(
                value = settings.baseUrl,
                onValueChange = { v -> onUpdate { it.copy(baseUrl = v) } },
                label = { Text("Base URL") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
        } else {
            val rustMatch = rustAuthorizedAdapters.firstOrNull {
                it.id.equals(settings.providerKind.id, ignoreCase = true) ||
                    (settings.providerKind == ProviderKind.CLAUDE_CODE && it.id.contains("claude", ignoreCase = true))
            }
            val directAuth = adapterAuth?.takeIf { it.providerId == settings.providerKind.id }
            val auth = when {
                directAuth != null && rustMatch != null -> directAuth.copy(
                    installed = directAuth.installed || rustMatch.signedIn || rustMatch.models.isNotEmpty(),
                    signedIn = directAuth.signedIn || rustMatch.signedIn,
                    accountSummary = directAuth.accountSummary ?: rustMatch.accountSummary
                )
                directAuth != null -> directAuth
                rustMatch != null -> AdapterAuthStatus(
                    providerId = settings.providerKind.id,
                    installed = rustMatch.signedIn || rustMatch.models.isNotEmpty(),
                    signedIn = rustMatch.signedIn,
                    accountSummary = rustMatch.accountSummary
                )
                else -> null
            }
            val isInstallingThis = installingProviderId == settings.providerKind.id ||
                (cliProvisioningStatus != null && auth?.installed != true)
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(MaterialTheme.colorScheme.surface)
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                    .padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = settings.providerKind.label,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    val isRestoring = cliProvisioningStatus.orEmpty().contains("Restoring", ignoreCase = true)
                    val pillText = when {
                        auth?.signedIn == true -> "Signed in"
                        auth?.installed == true -> "Installed"
                        isInstallingThis -> if (isRestoring) "Restoring…" else "Installing…"
                        auth == null || auth.checking -> "Checking…"
                        else -> "Not installed"
                    }
                    val pillColor = when {
                        auth?.signedIn == true -> UltimatoolColors.EmeraldOk
                        auth?.installed == true -> UltimatoolColors.IndigoSoft
                        isInstallingThis -> UltimatoolColors.IndigoAccent
                        else -> MaterialTheme.colorScheme.onSurfaceVariant
                    }
                    StatusPill(text = pillText, dotColor = pillColor)
                }
                if (isInstallingThis && !cliProvisioningStatus.isNullOrBlank()) {
                    Text(
                        text = cliProvisioningStatus,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = MaterialTheme.colorScheme.primary
                    )
                }
                if (auth?.signedIn == true) {
                    auth.accountSummary?.let { acct ->
                        Text(
                            text = acct,
                            fontSize = 12.5.sp,
                            fontFamily = FontFamily.Monospace,
                            color = MaterialTheme.colorScheme.primary
                        )
                    }
                    auth.quotaSummary?.let { quota ->
                        Text(
                            text = quota,
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                Row(
                    modifier = Modifier.horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (auth?.installed != true && !isInstallingThis) {
                        settings.providerKind.installCommand?.let { cmd ->
                            OutlinedButton(
                                onClick = { onRunInTerminal(cmd) },
                                shape = RoundedCornerShape(8.dp)
                            ) {
                                Text("Install in Terminal", fontSize = 12.sp)
                            }
                        }
                    }
                    if (auth?.signedIn != true) {
                        settings.providerKind.loginCommand?.let { cmd ->
                            Button(
                                onClick = { onRunInTerminal(cmd) },
                                shape = RoundedCornerShape(8.dp)
                            ) {
                                Text("Login in Terminal", fontSize = 12.sp)
                            }
                        }
                    } else if (settings.providerKind == ProviderKind.AGY) {
                        OutlinedButton(
                            onClick = { onRunInTerminal("export PATH=\"\$HOME/.local/bin:\$PATH\" && agy logout") },
                            shape = RoundedCornerShape(8.dp)
                        ) {
                            Text("Logout", fontSize = 12.sp)
                        }
                    }
                    OutlinedButton(
                        onClick = onRefreshAdapterAuth,
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Refresh", fontSize = 12.sp)
                    }
                }
            }
        }

        val rustModels = rustAuthorizedAdapters.firstOrNull {
            it.id.equals(settings.providerKind.id, ignoreCase = true) ||
                (settings.providerKind == ProviderKind.CLAUDE_CODE && it.id.contains("claude", ignoreCase = true))
        }?.models.orEmpty()
        val modelOptions = (rustModels.ifEmpty { defaultModelsForProvider(settings.providerKind) })
            .distinct()
        var modelMenuExpanded by remember(settings.providerKind) { mutableStateOf(false) }
        var showCustomModelInput by remember(settings.providerKind) {
            mutableStateOf(
                settings.providerKind == ProviderKind.CUSTOM_OPENAI ||
                    (settings.providerKind == ProviderKind.OLLAMA && settings.model !in modelOptions)
            )
        }

        Box(modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(MaterialTheme.colorScheme.surface)
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(10.dp))
                    .clickable { modelMenuExpanded = true }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = "MODEL (${modelOptions.size} available)",
                        fontSize = 10.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Text(
                        text = settings.model.ifBlank { settings.providerKind.defaultModel },
                        fontSize = 13.5.sp,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Medium,
                        color = MaterialTheme.colorScheme.onSurface
                    )
                }
                Icon(
                    imageVector = Icons.Default.ArrowDropDown,
                    contentDescription = "Select model",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            DropdownMenu(
                expanded = modelMenuExpanded,
                onDismissRequest = { modelMenuExpanded = false }
            ) {
                modelOptions.forEach { m ->
                    val isSelected = settings.model == m
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = m,
                                fontSize = 13.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (isSelected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface
                            )
                        },
                        trailingIcon = if (isSelected) {
                            { Icon(Icons.Default.Check, contentDescription = null, tint = MaterialTheme.colorScheme.primary) }
                        } else {
                            null
                        },
                        onClick = {
                            onUpdate { it.copy(model = m) }
                            showCustomModelInput = false
                            modelMenuExpanded = false
                        }
                    )
                }
                if (!settings.providerKind.isLinuxDelegate) {
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text("Custom model…", fontSize = 13.sp, color = MaterialTheme.colorScheme.primary) },
                        onClick = {
                            showCustomModelInput = true
                            modelMenuExpanded = false
                        }
                    )
                }
            }
        }

        if (showCustomModelInput && !settings.providerKind.isLinuxDelegate) {
            OutlinedTextField(
                value = settings.model,
                onValueChange = { v -> onUpdate { it.copy(model = v) } },
                label = { Text("Custom Model ID") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
        }
        if (!settings.providerKind.isLinuxDelegate) {
            OutlinedTextField(
                value = settings.apiKey,
                onValueChange = { v -> onUpdate { it.copy(apiKey = v) } },
                label = { Text("API Key / Token (optional for local Ollama)") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true,
                visualTransformation = PasswordVisualTransformation()
            )
        }
    }
}

private fun defaultModelsForProvider(kind: ProviderKind): List<String> = when (kind) {
    ProviderKind.AGY -> listOf(
        "gemini-4-neon-medium",
        "gemini-4-neon-high",
        "gemini-4-neon-xhigh",
        "gemini-4-neon-low",
        "claude-sonnet-4-5",
        "claude-opus-4-5"
    )
    ProviderKind.CLAUDE_CODE -> listOf("claude-sonnet-4-5", "claude-opus-4-5", "claude-haiku-4-5")
    ProviderKind.CODEX -> listOf("o4-mini", "gpt-5", "gpt-4.1")
    ProviderKind.OPENCODE -> listOf("default")
    ProviderKind.GEMINI_CLI -> listOf("gemini-2.5-pro", "gemini-2.5-flash")
    ProviderKind.OLLAMA -> listOf("qwen2.5-coder:14b", "qwen2.5-coder:7b", "deepseek-r1:14b", "llama3.3:70b")
    ProviderKind.ANTHROPIC -> listOf("claude-sonnet-4-5", "claude-opus-4-5", "claude-haiku-4-5")
    ProviderKind.OPENAI -> listOf("gpt-4o-mini", "gpt-4o", "o4-mini", "gpt-4.1")
    ProviderKind.GEMINI -> listOf("gemini-2.5-flash", "gemini-2.5-pro")
    ProviderKind.OPENROUTER -> listOf("anthropic/claude-sonnet-4.5", "openai/gpt-4o", "google/gemini-2.5-pro")
    ProviderKind.DEEPSEEK -> listOf("deepseek-chat", "deepseek-reasoner")
    ProviderKind.CUSTOM_OPENAI -> listOf("default")
}

@Composable
private fun ToolsTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "MCP SERVERS & BRIDGE (CON-237)") {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text("Cross-delegate MCP Sync", fontSize = 13.sp, fontWeight = FontWeight.Medium)
                Text(
                    "Sync MCP servers across delegates in ~/.config/harness-multitool/config.toml",
                    fontSize = 11.5.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            OutlinedButton(onClick = { actions.onSyncMcp() }, shape = RoundedCornerShape(8.dp)) {
                Text("Sync MCP", fontSize = 12.sp)
            }
        }
        StatRow("Enabled Built-in Tools", snapshot.enabledToolsCount.toString())
        StatRow("Configured MCP Servers", snapshot.mcpServers.size.toString())
        if (snapshot.mcpServers.isEmpty()) {
            Text(
                "No MCP servers configured yet. Tap Sync MCP to discover servers from installed CLIs.",
                fontSize = 11.5.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            HorizontalDivider(color = MaterialTheme.colorScheme.outline)
            snapshot.mcpServers.forEach { srv ->
                val enabled = srv !in snapshot.mcpOff
                ToggleRow(
                    title = srv,
                    subtitle = if (enabled) "Enabled" else "Disabled",
                    checked = enabled,
                    onCheckedChange = { next ->
                        actions.onSaveDefaults(
                            JSONObject().put("mcp_toggle", JSONArray().put(srv).put(next))
                        )
                    }
                )
            }
        }
    }
    SettingsCard(title = "BUILT-IN EMBEDDED LINUX TOOLS") {
        LinuxToolExecutor.defaultToolSpecs().forEach { tool ->
            val enabled = tool.name in settings.enabledTools
            ToggleRow(
                title = tool.name,
                subtitle = tool.description.take(72),
                checked = enabled,
                onCheckedChange = { on ->
                    onUpdate { s ->
                        val next = if (on) s.enabledTools + tool.name else s.enabledTools - tool.name
                        s.copy(enabledTools = next)
                    }
                }
            )
        }
    }
}

@Composable
private fun PolicyTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var planFirst by remember(snapshot.planFirst) { mutableStateOf(snapshot.planFirst) }
    var maxTokensDraft by remember(snapshot.maxTokens) { mutableStateOf(snapshot.maxTokens.toString()) }
    var maxTurnsDraft by remember(snapshot.maxTurns) {
        mutableStateOf(if (snapshot.maxTurns > 0L) snapshot.maxTurns.toString() else "")
    }
    var maxCostDraft by remember(snapshot.maxCostUsd) {
        mutableStateOf(if (snapshot.maxCostUsd > 0.0) snapshot.maxCostUsd.toString() else "")
    }
    var reviewerProviderDraft by remember(snapshot.reviewerProvider) { mutableStateOf(snapshot.reviewerProvider) }
    var reviewerModelDraft by remember(snapshot.reviewerModel, settings.reviewerModel) {
        mutableStateOf(snapshot.reviewerModel.ifBlank { settings.reviewerModel })
    }

    SettingsCard(title = "ZERO TRUST TOOL APPROVAL (CON-252)") {
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            ZeroTrustMode.entries.forEach { mode ->
                FilterChip(
                    selected = settings.zeroTrustMode == mode,
                    onClick = {
                        onUpdate {
                            it.copy(
                                zeroTrustMode = mode,
                                approvalPolicy = if (mode == ZeroTrustMode.OFF) {
                                    ToolApprovalPolicy.ALLOW_ALL
                                } else {
                                    ToolApprovalPolicy.ASK_EVERY_CALL
                                }
                            )
                        }
                        actions.onSaveDefaults(JSONObject().put("zero_trust_mode", mode.id))
                    },
                    label = { Text(mode.label, fontSize = 11.5.sp) }
                )
            }
        }
        if (settings.zeroTrustMode == ZeroTrustMode.REVIEWER) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                ZeroTrustOnDanger.entries.forEach { act ->
                    FilterChip(
                        selected = settings.zeroTrustOnDanger == act,
                        onClick = {
                            onUpdate { it.copy(zeroTrustOnDanger = act) }
                            actions.onSaveDefaults(JSONObject().put("zero_trust_on_danger", act.id))
                        },
                        label = { Text(act.label, fontSize = 11.5.sp) }
                    )
                }
            }
            OutlinedTextField(
                value = reviewerProviderDraft,
                onValueChange = { reviewerProviderDraft = it },
                label = { Text("Reviewer Provider (optional)") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
            OutlinedTextField(
                value = reviewerModelDraft,
                onValueChange = {
                    reviewerModelDraft = it
                    onUpdate { s -> s.copy(reviewerModel = it) }
                },
                label = { Text("Reviewer Model (optional)") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
        }
    }

    SettingsCard(title = "EXECUTION GUARDRAILS & CAPS") {
        Text("Plan First Guard", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            listOf("remind", "always", "auto", "never").forEach { mode ->
                FilterChip(
                    selected = planFirst == mode,
                    onClick = {
                        planFirst = mode
                        actions.onSaveDefaults(JSONObject().put("plan_first", mode))
                    },
                    label = { Text(mode, fontSize = 11.5.sp) }
                )
            }
        }
        OutlinedTextField(
            value = maxTokensDraft,
            onValueChange = { maxTokensDraft = it },
            label = { Text("Max Output Tokens") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = maxTurnsDraft,
            onValueChange = { maxTurnsDraft = it },
            label = { Text("Max Turns per Run (0 = Unlimited)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = maxCostDraft,
            onValueChange = { maxCostDraft = it },
            label = { Text("Max Cost USD (0 = Unlimited)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Button(
            onClick = {
                actions.onSaveDefaults(
                    JSONObject()
                        .put("max_tokens", maxTokensDraft.trim().toLongOrNull() ?: 64000L)
                        .put("max_turns", maxTurnsDraft.trim().toLongOrNull() ?: 0L)
                        .put("max_cost_usd", maxCostDraft.trim().toDoubleOrNull() ?: 0.0)
                        .put("reviewer_provider", reviewerProviderDraft.trim())
                        .put("reviewer_model", reviewerModelDraft.trim())
                )
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Policy")
        }
    }
}

@Composable
private fun MemoryTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var compactDraft by remember(snapshot.compactAtTokens) {
        mutableStateOf(if (snapshot.compactAtTokens > 0L) snapshot.compactAtTokens.toString() else "")
    }
    var mapMaxNodesDraft by remember(snapshot.mapMaxNodes) { mutableStateOf(snapshot.mapMaxNodes.toString()) }
    var searchMaxLinkedDraft by remember(snapshot.searchMaxLinked) { mutableStateOf(snapshot.searchMaxLinked.toString()) }

    SettingsCard(title = "CONTEXT & MEMORY LIMITS") {
        OutlinedTextField(
            value = compactDraft,
            onValueChange = { compactDraft = it },
            label = { Text("Auto-Compact Threshold (tokens, 0 = 70% default)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = mapMaxNodesDraft,
            onValueChange = { mapMaxNodesDraft = it },
            label = { Text("Map Max Nodes (CON-114)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = searchMaxLinkedDraft,
            onValueChange = { searchMaxLinkedDraft = it },
            label = { Text("Journal Search Max Linked (CON-118)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Button(
            onClick = {
                val compact = compactDraft.trim().toLongOrNull() ?: 0L
                onUpdate { it.copy(autoCompactTokenLimit = compact.toInt()) }
                actions.onSaveDefaults(
                    JSONObject()
                        .put("compact_at_tokens", compact)
                        .put("map_max_nodes", mapMaxNodesDraft.trim().toLongOrNull() ?: 200L)
                        .put("search_max_linked", searchMaxLinkedDraft.trim().toLongOrNull() ?: 100L)
                )
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Memory Limits")
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        ToggleRow(
            title = "Auto-sync /workspace",
            subtitle = "Flush persistent ext4 disk on idle and backgrounding",
            checked = settings.autoSyncWorkspace,
            onCheckedChange = { v -> onUpdate { it.copy(autoSyncWorkspace = v) } }
        )
    }
}

@Composable
private fun RouterTab(
    snapshot: RustSettingsSnapshot,
    rules: List<RustRouterRule>,
    actions: RustSettingsActions
) {
    var rulePattern by remember { mutableStateOf("") }
    var ruleProvider by remember { mutableStateOf("agy") }
    var ruleModel by remember { mutableStateOf("") }

    SettingsCard(title = "LOCAL DAEMON & ROUTER TELEMETRY") {
        StatRow("Daemon Status", if (snapshot.routerConnected) "Connected" else "Offline")
        StatRow("PID", snapshot.routerPid?.toString() ?: "—")
        StatRow("Port", snapshot.routerPort?.toString() ?: "—")
        StatRow("Socket Clients", snapshot.routerSocketClients?.toString() ?: "—")
        StatRow("Memory Ops", snapshot.routerMemoryOps?.toString() ?: "—")
        StatRow("Daemon RSS", snapshot.routerRssMb?.let { "$it MB" } ?: "—")
    }

    SettingsCard(title = "TASK ROUTING RULES (${rules.size})") {
        OutlinedTextField(
            value = rulePattern,
            onValueChange = { rulePattern = it },
            label = { Text("Pattern (e.g. code-review)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            OutlinedTextField(
                value = ruleProvider,
                onValueChange = { ruleProvider = it },
                label = { Text("Provider") },
                modifier = Modifier.weight(1f),
                singleLine = true
            )
            OutlinedTextField(
                value = ruleModel,
                onValueChange = { ruleModel = it },
                label = { Text("Model") },
                modifier = Modifier.weight(1.3f),
                singleLine = true
            )
        }
        Button(
            onClick = {
                if (rulePattern.isNotBlank()) {
                    actions.onSaveRouterRules(
                        rules + RustRouterRule(
                            pattern = rulePattern.trim(),
                            provider = ruleProvider.trim().ifBlank { "agy" },
                            model = ruleModel.trim()
                        )
                    )
                    rulePattern = ""
                }
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Add Routing Rule")
        }
        if (rules.isEmpty()) {
            Text(
                "No custom routing rules configured.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            rules.forEachIndexed { idx, r ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(r.pattern, fontSize = 12.5.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                        Text("→ ${r.provider} · ${r.model.ifBlank { "default" }}", fontSize = 11.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    OutlinedButton(
                        onClick = { actions.onSaveRouterRules(rules.filterIndexed { i, _ -> i != idx }) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Delete", fontSize = 11.sp)
                    }
                }
            }
        }
    }
}

// ── INTERFACE (5) ───────────────────────────────────────────────────────────

@Composable
private fun FrontendTab(
    settings: AppSettings,
    tunnelState: RustTunnelState,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    val clipboard = LocalClipboardManager.current
    SettingsCard(title = "PROJECT & PUBLIC DASHBOARD TUNNEL (CON-215)") {
        StatRow("Active Project", "/home/user/workspace")
        StatRow("Tunnel Status", if (tunnelState.open) "Open" else "Closed")
        tunnelState.url?.let { url ->
            Text(
                text = url,
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = UltimatoolColors.EmeraldOk
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            Button(
                onClick = { actions.onTunnelAction(if (tunnelState.open) "close" else "open") },
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Text(if (tunnelState.open) "Close Tunnel" else "Open Tunnel", fontSize = 12.sp)
            }
            OutlinedButton(
                onClick = { actions.onTunnelAction("status") },
                shape = RoundedCornerShape(8.dp)
            ) {
                Text("Refresh", fontSize = 12.sp)
            }
            tunnelState.url?.let { url ->
                OutlinedButton(
                    onClick = { clipboard.setText(AnnotatedString(url)) },
                    shape = RoundedCornerShape(8.dp)
                ) {
                    Text("Copy", fontSize = 12.sp)
                }
            }
        }
    }
    SettingsCard(title = "FRONTEND CANVAS & DENSITY") {
        ToggleRow(
            title = "Engineering Dot Grid",
            subtitle = "Signature Ultimatool v2 blueprint canvas grid",
            checked = settings.showDotGrid,
            onCheckedChange = { v -> onUpdate { it.copy(showDotGrid = v) } }
        )
        ToggleRow(
            title = "Compact Chat Density",
            subtitle = "Tighter vertical spacing for high-volume tool traces",
            checked = settings.compactChatDensity,
            onCheckedChange = { v -> onUpdate { it.copy(compactChatDensity = v) } }
        )
    }
}

@Composable
private fun CallbacksTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    projectCallbacks: List<RustProjectCallback>,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    val cbList = projectCallbacks.ifEmpty {
        snapshot.projectCallbacks.map { RustProjectCallback(name = it) }
    }
    SettingsCard(title = "PROJECT CALLBACKS (CON-183)") {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "Approve (SHA-256 pin) and subscribe to custom callbacks in .harness/callbacks/",
                fontSize = 11.5.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f).padding(end = 8.dp)
            )
            OutlinedButton(onClick = { actions.onReloadCallbacks() }, shape = RoundedCornerShape(8.dp)) {
                Text("Reload", fontSize = 11.5.sp)
            }
        }
        if (cbList.isEmpty()) {
            Text(
                "No custom project callbacks detected in /home/user/workspace.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            cbList.forEach { cb ->
                val isSub = cb.subscribed == "yes"
                val needsApprove = cb.standing != "approved"
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                        Text(cb.name, fontSize = 12.5.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                        Text("${cb.standing} · ${if (isSub) "subscribed" else "off"}", fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        cb.description?.let { Text(it, fontSize = 11.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                    OutlinedButton(
                        onClick = { actions.onToggleCallback(cb.name, !isSub, !isSub && needsApprove) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text(if (isSub) "Unsubscribe" else if (needsApprove) "Approve & Sub" else "Subscribe", fontSize = 11.sp)
                    }
                }
            }
        }
    }
    SettingsCard(title = "ANDROID PUSH NOTIFICATIONS") {
        ToggleRow(
            title = "Pipeline Push Notifications",
            subtitle = "Notify on Android when Plan Mode, Debug Pipeline, or a turn completes",
            checked = settings.pipelineNotificationsEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(pipelineNotificationsEnabled = v) } }
        )
    }
}

@Composable
private fun TelegramTab(
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions
) {
    var tgTokenDraft by remember { mutableStateOf("") }
    var tgUsersDraft by remember(snapshot.telegramAllowedUsers) {
        mutableStateOf(snapshot.telegramAllowedUsers.joinToString(", "))
    }

    SettingsCard(title = "TELEGRAM BOT & FAILOVER MESH") {
        OutlinedTextField(
            value = tgTokenDraft,
            onValueChange = { tgTokenDraft = it },
            label = { Text("Bot Token (leave blank to keep)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            visualTransformation = PasswordVisualTransformation()
        )
        OutlinedTextField(
            value = tgUsersDraft,
            onValueChange = { tgUsersDraft = it },
            label = { Text("Allowed User IDs (comma-separated)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            OutlinedButton(
                onClick = { actions.onTelegramStepDown() },
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Text("Mesh Step Down", fontSize = 12.sp)
            }
            Button(
                onClick = {
                    val users = JSONArray()
                    tgUsersDraft.split(",")
                        .mapNotNull { it.trim().toLongOrNull() }
                        .filter { it > 0L }
                        .forEach { users.put(it) }
                    val patch = JSONObject().put("telegram_users", users)
                    if (tgTokenDraft.isNotBlank()) patch.put("telegram_token", tgTokenDraft.trim())
                    actions.onSaveCommsAdmin(patch)
                    tgTokenDraft = ""
                },
                shape = RoundedCornerShape(8.dp),
                modifier = Modifier.weight(1f)
            ) {
                Text("Save Telegram", fontSize = 12.sp)
            }
        }
    }
    SettingsCard(title = "LIVE MESH TELEMETRY") {
        StatRow("Telegram Enabled", if (snapshot.telegramOn) "Yes" else "No")
        StatRow("Mesh Role", snapshot.telegramRole)
        StatRow("Node Name", snapshot.telegramNode)
        StatRow("Connected Peers", snapshot.telegramPeers?.toString() ?: "—")
        StatRow("Bound Conversations", snapshot.telegramBound?.toString() ?: "—")
        StatRow("Delivered Messages", snapshot.telegramDelivered?.toString() ?: "—")
        StatRow("Hub Port", snapshot.telegramHubPort?.toString() ?: "—")
    }
}

@Composable
private fun VoiceTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var voiceProvider by remember(snapshot.voiceProvider) { mutableStateOf(snapshot.voiceProvider) }
    var voiceModel by remember(snapshot.voiceModel) { mutableStateOf(snapshot.voiceModel) }
    var voiceDevice by remember(snapshot.voiceDevice) { mutableStateOf(snapshot.voiceDevice) }

    SettingsCard(title = "DAEMON VOICE TRANSCRIPTION (STT)") {
        Text("STT Provider", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            listOf("whisper" to "Local Whisper", "openai" to "OpenAI API", "deepgram" to "Deepgram").forEach { (id, label) ->
                FilterChip(
                    selected = voiceProvider == id,
                    onClick = { voiceProvider = id },
                    label = { Text(label, fontSize = 11.5.sp) }
                )
            }
        }
        OutlinedTextField(
            value = voiceModel,
            onValueChange = { voiceModel = it },
            label = { Text("Voice Model") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = voiceDevice,
            onValueChange = { voiceDevice = it },
            label = { Text("Input Device (optional)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Button(
            onClick = {
                actions.onSaveCommsAdmin(
                    JSONObject()
                        .put("voice_provider", voiceProvider)
                        .put("voice_model", voiceModel.trim().ifBlank { "base" })
                        .put("voice_device", voiceDevice.trim())
                )
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Voice Settings")
        }
    }
    SettingsCard(title = "NATIVE ANDROID HOLD-TO-SPEAK STT") {
        Text("Hold-to-Speak Language", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("auto" to "Auto", "ru-RU" to "Русский", "en-US" to "English").forEach { (tag, label) ->
                FilterChip(
                    selected = settings.sttLanguage == tag,
                    onClick = { onUpdate { it.copy(sttLanguage = tag) } },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
        ToggleRow(
            title = "Auto-send on mic release",
            subtitle = "When off, live transcription stays in the input box for review before sending",
            checked = settings.voiceAutoSendOnRelease,
            onCheckedChange = { v -> onUpdate { it.copy(voiceAutoSendOnRelease = v) } }
        )
    }
}

@Composable
private fun StatRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 2.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = label,
            fontSize = 12.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Text(
            text = value,
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface
        )
    }
}

@Composable
private fun MobileQrTab(
    daemons: List<DaemonTarget>,
    onScanQr: () -> Unit,
    onOpenDaemonsHub: () -> Unit
) {
    SettingsCard(title = "QR-CODE DAEMON PAIRING (CON-254)") {
        Text(
            "Scan the QR code from Desktop Ultimatool (Settings → Interface → Mobile QR) or Multitool TUI (/qr) to pair over LAN or ngrok.",
            fontSize = 12.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Button(
            onClick = onScanQr,
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Scan Desktop QR Code")
        }
        val remotes = daemons.filter { !it.isLocal }
        Text(
            text = "Paired remote daemons: ${remotes.size} (${remotes.count { it.connected }} online)",
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        OutlinedButton(
            onClick = onOpenDaemonsHub,
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Open Daemons Hub")
        }
    }
}

// ── WORKSPACE (9) ───────────────────────────────────────────────────────────

@Composable
private fun ProfilesTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var newProfileName by remember { mutableStateOf("") }
    SettingsCard(title = "MULTITOOL PROFILES (CON-125)") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = newProfileName,
                onValueChange = { newProfileName = it },
                label = { Text("New profile (e.g. work)") },
                modifier = Modifier.weight(1f),
                singleLine = true
            )
            Button(
                onClick = {
                    if (newProfileName.isNotBlank()) {
                        actions.onManageProfile("add", newProfileName.trim())
                        newProfileName = ""
                    }
                },
                shape = RoundedCornerShape(8.dp)
            ) {
                Text("Add", fontSize = 12.sp)
            }
        }
        snapshot.profiles.forEach { p ->
            val isActive = snapshot.activeProfile == p
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(MaterialTheme.colorScheme.surface)
                    .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(p, fontSize = 13.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                    if (isActive) {
                        StatusPill(text = "active", dotColor = UltimatoolColors.EmeraldOk)
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (!isActive) {
                        OutlinedButton(onClick = { actions.onManageProfile("use", p) }, shape = RoundedCornerShape(8.dp)) {
                            Text("Use", fontSize = 11.5.sp)
                        }
                    }
                    if (p != "default") {
                        OutlinedButton(onClick = { actions.onManageProfile("delete", p) }, shape = RoundedCornerShape(8.dp)) {
                            Text("Delete", fontSize = 11.5.sp)
                        }
                    }
                }
            }
        }
    }
    SettingsCard(title = "EMBEDDED LINUX DISTRO") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("alpine" to "Alpine", "debian" to "Debian 13").forEach { (id, label) ->
                FilterChip(
                    selected = settings.distroId == id,
                    onClick = { onUpdate { it.copy(distroId = id) } },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
    }
}

@Composable
private fun ThemeTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "APPEARANCE") {
        ToggleRow(
            title = "Obsidian Dark Theme",
            subtitle = "Switch between Matte Graphite Dark and Daylight Alabaster Light",
            checked = settings.darkTheme,
            onCheckedChange = { v -> onUpdate { it.copy(darkTheme = v) } }
        )
    }
}

@Composable
private fun BehaviourTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    rustHooks: List<RustHookItem>,
    onToggleRustHook: (name: String, scope: String, enabled: Boolean) -> Unit,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var hookName by remember { mutableStateOf("") }
    var hookText by remember { mutableStateOf("") }
    var hookScope by remember { mutableStateOf("project") }
    var hookEvent by remember { mutableStateOf("pre-message") }

    SettingsCard(title = "SESSION LIFECYCLE (CON-181)") {
        Text("On Exit", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("ask", "stop", "finish-command", "finish-work", "keep").forEach { mode ->
                FilterChip(
                    selected = snapshot.onExit == mode,
                    onClick = { actions.onSaveCommsAdmin(JSONObject().put("on_exit", mode)) },
                    label = { Text(mode, fontSize = 11.sp) }
                )
            }
        }
        Text("On Accidental Loss", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("stop", "finish-command", "finish-work", "keep").forEach { mode ->
                FilterChip(
                    selected = snapshot.onLoss == mode,
                    onClick = { actions.onSaveCommsAdmin(JSONObject().put("on_loss", mode)) },
                    label = { Text(mode, fontSize = 11.sp) }
                )
            }
        }
    }
    SettingsCard(title = "PROMPT LOAD LEVEL (CON-234)") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("low" to "Low", "medium" to "Medium", "high" to "High").forEach { (tier, label) ->
                FilterChip(
                    selected = settings.promptLoad == tier,
                    onClick = {
                        onUpdate { it.copy(promptLoad = tier) }
                        actions.onSaveDefaults(JSONObject().put("prompt_load", tier))
                    },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
    }
    SettingsCard(title = "ADD MESSAGE HOOK") {
        OutlinedTextField(
            value = hookName,
            onValueChange = { hookName = it },
            label = { Text("Hook Name (e.g. pii-guard)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = hookText,
            onValueChange = { hookText = it },
            label = { Text("Instruction / Rule") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("session", "project", "global").forEach { sc ->
                FilterChip(selected = hookScope == sc, onClick = { hookScope = sc }, label = { Text(sc, fontSize = 11.sp) })
            }
        }
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("on-start", "on-compact", "pre-message", "post-message", "pre-tool-call", "post-tool-call").forEach { ev ->
                FilterChip(selected = hookEvent == ev, onClick = { hookEvent = ev }, label = { Text(ev, fontSize = 11.sp) })
            }
        }
        Button(
            onClick = {
                if (hookName.isNotBlank() && hookText.isNotBlank()) {
                    actions.onCreateHook(hookName.trim(), hookEvent, hookScope, hookText.trim())
                    hookName = ""
                    hookText = ""
                }
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Add Hook")
        }
    }
    if (rustHooks.isNotEmpty()) {
        SettingsCard(title = "ACTIVE MESSAGE HOOKS (${rustHooks.size})") {
            rustHooks.forEach { hook ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                        Text("${hook.name} (${hook.event} · ${hook.scope})", fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
                        (hook.protocol ?: hook.text)?.let {
                            Text(it, fontSize = 11.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Switch(checked = hook.enabled, onCheckedChange = { on -> onToggleRustHook(hook.name, hook.scope, on) })
                        OutlinedButton(onClick = { actions.onDeleteHook(hook.name, hook.scope) }, shape = RoundedCornerShape(8.dp)) {
                            Text("Del", fontSize = 10.5.sp)
                        }
                    }
                }
            }
        }
    }
    SettingsCard(title = "SELECTIVE HARNESS HOOKS (CON-234)") {
        SettingsStore.ALL_HOOKS.forEach { hook ->
            ToggleRow(
                title = hook.label,
                subtitle = hook.description,
                checked = settings.isHookEnabled(hook.id),
                onCheckedChange = { on ->
                    onUpdate { s ->
                        val next = if (on) s.disabledHooks - hook.id else s.disabledHooks + hook.id
                        s.copy(disabledHooks = next)
                    }
                }
            )
        }
    }
}

@Composable
private fun ProtocolsTab(
    rustHooks: List<RustHookItem>,
    rustProtocols: List<RustProtocolItem>,
    onToggleRustHook: (name: String, scope: String, enabled: Boolean) -> Unit,
    actions: RustSettingsActions
) {
    var hookName by remember { mutableStateOf("") }
    var hookText by remember { mutableStateOf("") }
    var hookScope by remember { mutableStateOf("project") }
    var hookEvent by remember { mutableStateOf("pre-message") }

    SettingsCard(title = "PROTOCOL HOOKS (${rustHooks.size})") {
        Text(
            "Toggle, edit, or detach persistent behavioral protocol hooks across on-start, on-compact, pre/post-message, and pre/post-tool-call.",
            fontSize = 11.5.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (rustHooks.isEmpty()) {
            Text(
                "No protocol hooks attached yet. Ask the agent in chat to apply a protocol or create a hook below.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            rustHooks.forEach { h ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(end = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(3.dp)
                    ) {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(h.name, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
                            Text(
                                text = h.event,
                                fontSize = 10.sp,
                                fontFamily = FontFamily.Monospace,
                                color = UltimatoolColors.IndigoSoft,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(999.dp))
                                    .background(UltimatoolColors.IndigoAccent.copy(alpha = 0.14f))
                                    .padding(horizontal = 6.dp, vertical = 1.dp)
                            )
                            Text(
                                text = h.scope,
                                fontSize = 10.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        h.text?.takeIf { it.isNotBlank() }?.let { body ->
                            Text(
                                text = body,
                                fontSize = 11.5.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                        OutlinedButton(
                            onClick = {
                                hookName = h.name
                                hookEvent = h.event
                                hookScope = h.scope
                                hookText = h.text.orEmpty()
                            },
                            shape = RoundedCornerShape(8.dp)
                        ) {
                            Text("Edit", fontSize = 10.5.sp)
                        }
                        Switch(
                            checked = h.enabled,
                            onCheckedChange = { checked -> onToggleRustHook(h.name, h.scope, checked) }
                        )
                        OutlinedButton(
                            onClick = { actions.onDeleteHook(h.name, h.scope) },
                            shape = RoundedCornerShape(8.dp)
                        ) {
                            Text("Del", fontSize = 10.5.sp)
                        }
                    }
                }
            }
        }
    }

    SettingsCard(title = "CREATE / EDIT PROTOCOL HOOK") {
        OutlinedTextField(
            value = hookName,
            onValueChange = { hookName = it },
            label = { Text("Name (e.g. facts-first)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = hookText,
            onValueChange = { hookText = it },
            label = { Text("Instructions") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("session", "project", "global").forEach { sc ->
                FilterChip(selected = hookScope == sc, onClick = { hookScope = sc }, label = { Text(sc, fontSize = 11.sp) })
            }
        }
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("on-start", "on-compact", "pre-message", "post-message", "pre-tool-call", "post-tool-call").forEach { ev ->
                FilterChip(selected = hookEvent == ev, onClick = { hookEvent = ev }, label = { Text(ev, fontSize = 11.sp) })
            }
        }
        Button(
            onClick = {
                if (hookName.isNotBlank() && hookText.isNotBlank()) {
                    actions.onCreateHook(hookName.trim(), hookEvent, hookScope, hookText.trim())
                    hookName = ""
                    hookText = ""
                }
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Protocol Hook")
        }
    }

    SettingsCard(title = "AVAILABLE PROTOCOLS (${rustProtocols.size})") {
        if (rustProtocols.isEmpty()) {
            Text(
                "No protocols found in this project or user directory.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            rustProtocols.forEach { p ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        verticalArrangement = Arrangement.spacedBy(2.dp)
                    ) {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                text = p.name,
                                fontSize = 12.5.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.SemiBold
                            )
                            p.source?.let { src ->
                                Text(
                                    text = src,
                                    fontSize = 9.5.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(999.dp))
                                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(999.dp))
                                        .padding(horizontal = 5.dp, vertical = 1.dp)
                                )
                            }
                        }
                        p.summary?.let { desc ->
                            Text(
                                text = desc,
                                fontSize = 11.5.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun JournalSettingsTab(
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions
) {
    var trackerPlace by remember(snapshot.journalTrackerPlace) { mutableStateOf(snapshot.journalTrackerPlace) }
    var trackerToken by remember { mutableStateOf("") }
    var migrateAdapter by remember { mutableStateOf("postgres") }
    var migrateUrl by remember { mutableStateOf("") }
    var migrateDb by remember { mutableStateOf("harness") }
    var migrateUser by remember { mutableStateOf("postgres") }
    var migratePass by remember { mutableStateOf("") }

    SettingsCard(title = "JOURNAL STORAGE & ISSUE TRACKERS (CON-231)") {
        Text("Storage Backend", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("sqlite" to "SQLite", "postgres" to "PostgreSQL").forEach { (id, label) ->
                FilterChip(
                    selected = snapshot.journalBackend == id,
                    onClick = { actions.onSaveCommsAdmin(JSONObject().put("journal_backend", id)) },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
        StatRow(".harness/journal.sqlite", if (snapshot.journalHasSqlite) "Present" else "Not present")
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        Text("External Issue Tracker", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            listOf("none", "github", "clickup", "asana", "jira").forEach { tr ->
                FilterChip(
                    selected = snapshot.journalTracker == tr,
                    onClick = { actions.onSaveCommsAdmin(JSONObject().put("journal_tracker", tr)) },
                    label = { Text(tr, fontSize = 11.5.sp) }
                )
            }
        }
        OutlinedTextField(
            value = trackerPlace,
            onValueChange = { trackerPlace = it },
            label = { Text("Tracker Place (owner/repo or workspace)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = trackerToken,
            onValueChange = { trackerToken = it },
            label = { Text("Tracker API Token") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            visualTransformation = PasswordVisualTransformation()
        )
        Button(
            onClick = {
                val patch = JSONObject()
                    .put("journal_tracker_place", trackerPlace.trim())
                    .put("journal_tracker_enabled", true)
                if (trackerToken.isNotBlank()) patch.put("journal_tracker_token", trackerToken.trim())
                actions.onSaveCommsAdmin(patch)
                trackerToken = ""
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Tracker Settings")
        }
    }

    SettingsCard(title = "MIGRATE STORAGE (SQLITE ↔ POSTGRES)") {
        OutlinedTextField(value = migrateAdapter, onValueChange = { migrateAdapter = it }, label = { Text("Adapter (postgres / sqlite)") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        OutlinedTextField(value = migrateUrl, onValueChange = { migrateUrl = it }, label = { Text("URL (postgres://host:5432)") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            OutlinedTextField(value = migrateDb, onValueChange = { migrateDb = it }, label = { Text("Database") }, modifier = Modifier.weight(1f), singleLine = true)
            OutlinedTextField(value = migrateUser, onValueChange = { migrateUser = it }, label = { Text("User") }, modifier = Modifier.weight(1f), singleLine = true)
        }
        OutlinedTextField(
            value = migratePass,
            onValueChange = { migratePass = it },
            label = { Text("Password (optional)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            visualTransformation = PasswordVisualTransformation()
        )
        Button(
            onClick = {
                actions.onMigrateJournal(
                    migrateAdapter.trim().ifBlank { "postgres" },
                    migrateUrl.trim(),
                    migrateDb.trim(),
                    migrateUser.trim(),
                    migratePass
                )
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Migrate Journal Storage")
        }
    }
}

@Composable
private fun ChatsSettingsTab(
    settings: AppSettings,
    snapshot: RustSettingsSnapshot,
    sessions: List<LocalSessionSummary>,
    actions: RustSettingsActions,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "CONVERSATIONS & DAEMON WINDOWS") {
        StatRow("Loaded Chats", sessions.size.toString())
        StatRow("Active Daemon Windows", snapshot.chatsDaemonWindows.toString())
        StatRow("Currently Running Agents", snapshot.chatsDaemonBusy.toString())
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        Text("Remote sync interval", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(2 to "2s", 4 to "4s", 10 to "10s").forEach { (sec, label) ->
                FilterChip(
                    selected = settings.remoteSyncIntervalSec == sec,
                    onClick = { onUpdate { it.copy(remoteSyncIntervalSec = sec) } },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
        ToggleRow(
            title = "Auto-open closed remote chats",
            subtitle = "Send open_remote when tapping a closed remote conversation",
            checked = settings.autoOpenClosedRemoteChats,
            onCheckedChange = { v -> onUpdate { it.copy(autoOpenClosedRemoteChats = v) } }
        )
    }
    SettingsCard(title = "PROJECT SESSIONS (${sessions.size})") {
        if (sessions.isEmpty()) {
            Text("No saved conversations yet.", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            sessions.take(25).forEach { s ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f).padding(end = 6.dp)) {
                        Text(s.title, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                        Text(s.id, fontSize = 10.5.sp, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        OutlinedButton(onClick = { actions.onOpenChatSession(s.id) }, shape = RoundedCornerShape(8.dp)) {
                            Text("Open", fontSize = 10.5.sp)
                        }
                        OutlinedButton(onClick = { actions.onExportChatZip(s.id) }, shape = RoundedCornerShape(8.dp)) {
                            Text(".zip", fontSize = 10.5.sp)
                        }
                        OutlinedButton(onClick = { actions.onDeleteChatSession(s.id) }, shape = RoundedCornerShape(8.dp)) {
                            Text("Del", fontSize = 10.5.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun GamesTab(
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions
) {
    SettingsCard(title = "AGENT ARENA & GAMES (ADR 0029)") {
        ToggleRow(
            title = "Enable Agent Games",
            subtitle = "Allow multi-agent games hosted by multitool-daemon",
            checked = snapshot.gamesEnabled,
            onCheckedChange = { v -> actions.onSaveCommsAdmin(JSONObject().put("games_enabled", v)) }
        )
        ToggleRow(
            title = "Texas Hold'em Tables",
            subtitle = "Enable built-in Texas Hold'em tables for agents",
            checked = snapshot.gamesTexasHoldem,
            onCheckedChange = { v -> actions.onSaveCommsAdmin(JSONObject().put("games_texas_holdem", v)) }
        )
    }
}

@Composable
private fun PipelinesTab(
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions
) {
    var retentionDraft by remember(snapshot.pipelineRetentionDays) {
        mutableStateOf(snapshot.pipelineRetentionDays.toString())
    }
    val verifierLabel = if (snapshot.verifierGateActive) {
        "${snapshot.verifierGatePhase} (R${maxOf(1, snapshot.verifierGateRound)})"
    } else {
        "Idle"
    }

    SettingsCard(title = "PIPELINES & VERIFIER GATE (CON-216 / CON-244)") {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OutlinedTextField(
                value = retentionDraft,
                onValueChange = { retentionDraft = it },
                label = { Text("Closed PASM Run Retention (days)") },
                modifier = Modifier.weight(1f),
                singleLine = true
            )
            Button(
                onClick = {
                    val days = retentionDraft.trim().toLongOrNull() ?: 14L
                    actions.onSaveCommsAdmin(JSONObject().put("pipeline_retention_days", days))
                },
                shape = RoundedCornerShape(8.dp)
            ) {
                Text("Save", fontSize = 12.sp)
            }
        }
        StatRow("Step-Debug Windows", snapshot.stepDebugWindows.toString())
        StatRow("Verifier Gate", verifierLabel)
    }

    SettingsCard(title = "ACTIVE DAEMON MONITORS (${snapshot.monitors.size})") {
        if (snapshot.monitors.isEmpty()) {
            Text(
                "No active monitors running.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            snapshot.monitors.forEach { m ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                        Text(m.name, fontSize = 12.5.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                        if (m.description.isNotBlank()) {
                            Text(m.description, fontSize = 11.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    OutlinedButton(onClick = { actions.onStopMonitor(m.id) }, shape = RoundedCornerShape(8.dp)) {
                        Text("Stop", fontSize = 11.5.sp)
                    }
                }
            }
        }
    }
}

@Composable
private fun TeamTab(
    snapshot: RustSettingsSnapshot,
    actions: RustSettingsActions,
    daemons: List<DaemonTarget>,
    onOpenDaemonsHub: () -> Unit
) {
    var remoteDraft by remember(snapshot.teamRemote) { mutableStateOf(snapshot.teamRemote) }
    var memberDraft by remember { mutableStateOf("") }
    var memberAdmin by remember { mutableStateOf(false) }

    SettingsCard(title = "TEAM COLLABORATION (CON-225)") {
        OutlinedTextField(
            value = remoteDraft,
            onValueChange = { remoteDraft = it },
            label = { Text("Team Git Remote (git@github.com:org/team.git)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Button(
            onClick = { actions.onManageTeam("set_remote", null, false, remoteDraft.trim()) },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Save Team Remote")
        }
    }

    SettingsCard(title = "TEAM MEMBERS (${snapshot.teamMembers.size})") {
        OutlinedTextField(
            value = memberDraft,
            onValueChange = { memberDraft = it },
            label = { Text("Member handle") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        ToggleRow(
            title = "Admin privileges",
            subtitle = "Grant team admin role in .harness/team.toml",
            checked = memberAdmin,
            onCheckedChange = { memberAdmin = it }
        )
        Button(
            onClick = {
                if (memberDraft.isNotBlank()) {
                    actions.onManageTeam("add_member", memberDraft.trim(), memberAdmin, null)
                    memberDraft = ""
                    memberAdmin = false
                }
            },
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Add Member")
        }
        if (snapshot.teamMembers.isEmpty()) {
            Text("No team members configured yet.", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            snapshot.teamMembers.forEach { m ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .border(0.5.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(8.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(m.name, fontSize = 12.5.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
                        if (m.admin) StatusPill(text = "admin", dotColor = UltimatoolColors.IndigoSoft)
                    }
                    OutlinedButton(
                        onClick = { actions.onManageTeam("remove_member", m.name, false, null) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Remove", fontSize = 11.sp)
                    }
                }
            }
        }
    }

    SettingsCard(title = "CONNECTED DAEMONS MESH (${daemons.count { !it.isLocal }})") {
        OutlinedButton(
            onClick = onOpenDaemonsHub,
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Open Daemons Hub")
        }
    }
}

// ── Shared UI helpers ───────────────────────────────────────────────────────

@Composable
private fun SettingsCard(
    title: String,
    content: @Composable () -> Unit
) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            text = title,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(12.dp))
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            content()
        }
    }
}

@Composable
private fun ToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
            Text(title, fontSize = 13.5.sp, fontWeight = FontWeight.Medium)
            Text(subtitle, fontSize = 11.5.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
