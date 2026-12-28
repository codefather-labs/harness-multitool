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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.AdapterAuthStatus
import dev.ultimatool.android.agent.LinuxToolExecutor
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.RustAuthorizedAdapter
import dev.ultimatool.android.agent.RustBridgeStatus
import dev.ultimatool.android.agent.RustHookItem
import dev.ultimatool.android.agent.RustProtocolItem
import dev.ultimatool.android.agent.ToolApprovalPolicy
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.harness.ZeroTrustMode
import dev.ultimatool.android.harness.ZeroTrustOnDanger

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
    onToggleRustHook: (name: String, scope: String, enabled: Boolean) -> Unit = { _, _, _ -> },
    onBindProtocol: (name: String) -> Unit = {},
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
                SettingsTab.TOOLS -> ToolsTab(settings, onUpdate)
                SettingsTab.POLICY -> PolicyTab(settings, onUpdate)
                SettingsTab.MEMORY -> MemoryTab(settings, onUpdate)
                SettingsTab.ROUTER -> RouterTab(settings, onUpdate)
                // INTERFACE (5)
                SettingsTab.FRONTEND -> FrontendTab(settings, onUpdate)
                SettingsTab.CALLBACKS -> CallbacksTab(settings, onUpdate)
                SettingsTab.TELEGRAM -> TelegramTab(settings, onUpdate)
                SettingsTab.VOICE -> VoiceTab(settings, onUpdate)
                SettingsTab.MOBILE_QR -> MobileQrTab(daemons, onScanQr, onOpenDaemonsHub)
                // WORKSPACE (9)
                SettingsTab.PROFILES -> ProfilesTab(settings, onUpdate)
                SettingsTab.THEME -> ThemeTab(settings, onUpdate)
                SettingsTab.BEHAVIOUR -> BehaviourTab(settings, rustHooks, onToggleRustHook, onUpdate)
                SettingsTab.PROTOCOLS -> ProtocolsTab(
                    rustHooks = rustHooks,
                    rustProtocols = rustProtocols,
                    onToggleRustHook = onToggleRustHook,
                    onBindProtocol = onBindProtocol
                )
                SettingsTab.JOURNAL -> JournalSettingsTab(settings, onUpdate)
                SettingsTab.CHATS -> ChatsSettingsTab(settings, onUpdate)
                SettingsTab.GAMES -> GamesTab(settings, onUpdate)
                SettingsTab.PIPELINES -> PipelinesTab(settings, onUpdate)
                SettingsTab.TEAM -> TeamTab(daemons, onOpenDaemonsHub)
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
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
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
    SettingsCard(title = "MCP SERVERS (CON-237)") {
        OutlinedTextField(
            value = settings.mcpServersSummary,
            onValueChange = { v -> onUpdate { it.copy(mcpServersSummary = v) } },
            label = { Text("Extra MCP server endpoints (comma-separated)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
    }
}

@Composable
private fun PolicyTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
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
                        onClick = { onUpdate { it.copy(zeroTrustOnDanger = act) } },
                        label = { Text(act.label, fontSize = 11.5.sp) }
                    )
                }
            }
            OutlinedTextField(
                value = settings.reviewerModel,
                onValueChange = { v -> onUpdate { it.copy(reviewerModel = v) } },
                label = { Text("Security Reviewer Model (optional)") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
        }
        Text(
            text = "Effective policy: ${settings.effectiveApprovalPolicy().name}",
            fontSize = 11.5.sp,
            fontFamily = FontFamily.Monospace,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

@Composable
private fun MemoryTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "CONTEXT COMPACTION & WORKSPACE SYNC") {
        Text("Auto-compact token limit", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            listOf(
                0 to "Auto",
                64_000 to "64k",
                128_000 to "128k",
                256_000 to "256k",
                512_000 to "512k",
                1_000_000 to "1M"
            ).forEach { (limit, label) ->
                FilterChip(
                    selected = settings.autoCompactTokenLimit == limit,
                    onClick = { onUpdate { it.copy(autoCompactTokenLimit = limit) } },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
        ToggleRow(
            title = "Auto-sync /workspace",
            subtitle = "Persist embedded Linux /workspace to Android storage after every turn",
            checked = settings.autoSyncWorkspace,
            onCheckedChange = { v -> onUpdate { it.copy(autoSyncWorkspace = v) } }
        )
    }
}

@Composable
private fun RouterTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "MODEL ROUTER RULES") {
        OutlinedTextField(
            value = settings.routerRuleSummary,
            onValueChange = { v -> onUpdate { it.copy(routerRuleSummary = v) } },
            label = { Text("Active Routing Rule") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Text(
            "Controls which provider/model handles turns when multiple adapters are configured.",
            fontSize = 11.5.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

// ── INTERFACE (5) ───────────────────────────────────────────────────────────

@Composable
private fun FrontendTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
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
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "SESSION CALLBACKS & ANDROID NOTIFICATIONS") {
        OutlinedTextField(
            value = settings.callbackUrl,
            onValueChange = { v -> onUpdate { it.copy(callbackUrl = v) } },
            label = { Text("Session Callback URL (optional)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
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
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "TELEGRAM BRIDGE") {
        ToggleRow(
            title = "Telegram Bridge Sync",
            subtitle = "Mirror notifications and approvals with connected remote master daemon",
            checked = settings.telegramBridgeEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(telegramBridgeEnabled = v) } }
        )
    }
}

@Composable
private fun VoiceTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "NATIVE ANDROID SPEECH-TO-TEXT") {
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
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "ACTIVE PROFILE & EMBEDDED LINUX") {
        OutlinedTextField(
            value = settings.profileName,
            onValueChange = { v -> onUpdate { it.copy(profileName = v) } },
            label = { Text("Profile Name") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Text("Default Embedded Linux Distro", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("alpine" to "Alpine", "debian" to "Debian").forEach { (id, label) ->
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
    SettingsCard(title = "THEME") {
        ToggleRow(
            title = "Obsidian Dark Theme",
            subtitle = "Switch between Obsidian Dark and Daylight Alabaster Light",
            checked = settings.darkTheme,
            onCheckedChange = { v -> onUpdate { it.copy(darkTheme = v) } }
        )
    }
}

@Composable
private fun BehaviourTab(
    settings: AppSettings,
    rustHooks: List<RustHookItem>,
    onToggleRustHook: (name: String, scope: String, enabled: Boolean) -> Unit,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "PROMPT LOAD LEVEL (CON-234)") {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("low" to "Low", "medium" to "Medium", "high" to "High").forEach { (tier, label) ->
                FilterChip(
                    selected = settings.promptLoad == tier,
                    onClick = { onUpdate { it.copy(promptLoad = tier) } },
                    label = { Text(label, fontSize = 12.sp) }
                )
            }
        }
    }
    if (rustHooks.isNotEmpty()) {
        SettingsCard(title = "PROJECT & GLOBAL HOOKS (RUST BACKEND)") {
            rustHooks.forEach { hook ->
                ToggleRow(
                    title = "${hook.name} (${hook.event})",
                    subtitle = "${hook.scope} · ${hook.protocol ?: hook.text?.take(56) ?: "active"}",
                    checked = hook.enabled,
                    onCheckedChange = { on -> onToggleRustHook(hook.name, hook.scope, on) }
                )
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
    onBindProtocol: (name: String) -> Unit
) {
    SettingsCard(title = "PROTOCOL HOOKS (${rustHooks.size})") {
        Text(
            "Toggle persistent behavioral protocol hooks across on-start, on-compact, pre/post-message, and pre/post-tool-call.",
            fontSize = 11.5.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (rustHooks.isEmpty()) {
            Text(
                "No protocol hooks attached yet. Bind a protocol below or propose one in chat with /protocol <name>.",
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
                    Switch(
                        checked = h.enabled,
                        onCheckedChange = { checked -> onToggleRustHook(h.name, h.scope, checked) }
                    )
                }
            }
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
                        modifier = Modifier
                            .weight(1f)
                            .padding(end = 8.dp),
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
                    OutlinedButton(
                        onClick = { onBindProtocol(p.name) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Bind", fontSize = 11.5.sp)
                    }
                }
            }
        }
    }
}

@Composable
private fun JournalSettingsTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "JOURNAL STORAGE & DOCS MIRROR") {
        ToggleRow(
            title = "Auto-mirror docs & journal",
            subtitle = "Keep project specifications, constraints and journal entries aligned",
            checked = settings.journalAutoMirror,
            onCheckedChange = { v -> onUpdate { it.copy(journalAutoMirror = v) } }
        )
        Text(
            "Per-project & per-conversation entries are managed in Sidebar → Journal, Graph & Flowcharts.",
            fontSize = 11.5.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

@Composable
private fun ChatsSettingsTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "REMOTE CONVERSATION SYNC (CON-254)") {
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
            subtitle = "Send open_remote to the owning daemon when tapping a red/closed conversation",
            checked = settings.autoOpenClosedRemoteChats,
            onCheckedChange = { v -> onUpdate { it.copy(autoOpenClosedRemoteChats = v) } }
        )
    }
}

@Composable
private fun GamesTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "HARNESS AGENT GAMES") {
        ToggleRow(
            title = "Enable Harness Games",
            subtitle = "Allow agent table games on connected remote daemons",
            checked = settings.gamesEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(gamesEnabled = v) } }
        )
    }
}

@Composable
private fun PipelinesTab(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "TASK-SPECIFIC PIPELINES (CON-226)") {
        Text(
            "Each pipeline serves its own task independently — there is no global default pipeline mode.",
            fontSize = 11.5.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        ToggleRow(
            title = "Planning Pipeline",
            subtitle = "Read-only research, architecture maps and user approval gate before edits",
            checked = settings.planPipelineEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(planPipelineEnabled = v) } }
        )
        ToggleRow(
            title = "Debug Pipeline Step Approval",
            subtitle = "Pause at /debug/approve breakpoints during callback verification",
            checked = settings.debugPipelineStepApproval,
            onCheckedChange = { v -> onUpdate { it.copy(debugPipelineStepApproval = v) } }
        )
        ToggleRow(
            title = "Verifier-Subagent Gate (CON-244)",
            subtitle = "Require independent verification proof before closing pipeline todos",
            checked = settings.verifierGateEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(verifierGateEnabled = v) } }
        )
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        Text("Orchestration Max Parallel Agents", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(2, 4, 8).forEach { count ->
                FilterChip(
                    selected = settings.orchestrationMaxAgents == count,
                    onClick = { onUpdate { it.copy(orchestrationMaxAgents = count) } },
                    label = { Text("$count agents", fontSize = 12.sp) }
                )
            }
        }
    }
}

@Composable
private fun TeamTab(
    daemons: List<DaemonTarget>,
    onOpenDaemonsHub: () -> Unit
) {
    SettingsCard(title = "CONNECTED DAEMONS MESH (CON-240)") {
        val remotes = daemons.filter { !it.isLocal }
        if (remotes.isEmpty()) {
            Text(
                "No remote PCs paired yet. Pair any LAN or ngrok multitool-daemon via Mobile QR or Daemons Hub.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        } else {
            remotes.forEach { d ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(d.name, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                    StatusPill(
                        text = if (d.connected) "Connected" else "Offline",
                        dotColor = if (d.connected) UltimatoolColors.EmeraldOk else MaterialTheme.colorScheme.error
                    )
                }
            }
        }
        Button(
            onClick = onOpenDaemonsHub,
            shape = RoundedCornerShape(8.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            Text("Manage Remote Daemons")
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
