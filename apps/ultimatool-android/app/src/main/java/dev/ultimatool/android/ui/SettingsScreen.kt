package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material3.Button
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
import dev.ultimatool.android.agent.LinuxToolExecutor
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy
import dev.ultimatool.android.daemon.DaemonTarget
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.harness.ZeroTrustMode
import dev.ultimatool.android.harness.ZeroTrustOnDanger

private enum class SettingsFloor(val label: String) {
    CORE("CORE"),
    INTERFACE("INTERFACE"),
    WORKSPACE("WORKSPACE")
}

@Composable
fun SettingsScreen(
    settings: AppSettings,
    daemons: List<DaemonTarget>,
    onOpenDrawer: () -> Unit,
    onOpenDaemonsHub: () -> Unit,
    onRunInTerminal: (String) -> Unit,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    var activeFloor by remember { mutableStateOf(SettingsFloor.CORE) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
    ) {
        // Top header matching mobile_v1_05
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
                text = "v0.2",
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(6.dp))
                    .padding(horizontal = 6.dp, vertical = 2.dp)
            )
        }

        // Desktop-parity 3-Floor Selector (CORE | INTERFACE | WORKSPACE)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface)
                .padding(horizontal = 14.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            SettingsFloor.entries.forEach { floor ->
                FilterChip(
                    selected = activeFloor == floor,
                    onClick = { activeFloor = floor },
                    label = { Text(floor.label, fontSize = 11.5.sp, fontWeight = FontWeight.SemiBold) }
                )
            }
        }

        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            when (activeFloor) {
                SettingsFloor.CORE -> CoreSettingsFloor(
                    settings = settings,
                    daemons = daemons,
                    onOpenDaemonsHub = onOpenDaemonsHub,
                    onRunInTerminal = onRunInTerminal,
                    onUpdate = onUpdate
                )
                SettingsFloor.INTERFACE -> InterfaceSettingsFloor(
                    settings = settings,
                    onUpdate = onUpdate
                )
                SettingsFloor.WORKSPACE -> WorkspaceSettingsFloor(
                    settings = settings,
                    onUpdate = onUpdate
                )
            }
            Spacer(Modifier.height(20.dp))
        }
    }
}

@Composable
private fun CoreSettingsFloor(
    settings: AppSettings,
    daemons: List<DaemonTarget>,
    onOpenDaemonsHub: () -> Unit,
    onRunInTerminal: (String) -> Unit,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "PROVIDER · DIRECT HTTP APIS") {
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
        Spacer(Modifier.height(6.dp))
        Text(
            "EMBEDDED LINUX CLI ADAPTERS (RUN INSIDE LINUX 7.3+)",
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
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                settings.providerKind.installCommand?.let { cmd ->
                    OutlinedButton(
                        onClick = { onRunInTerminal(cmd) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Install in Terminal", fontSize = 12.sp)
                    }
                }
                settings.providerKind.loginCommand?.let { cmd ->
                    Button(
                        onClick = { onRunInTerminal(cmd) },
                        shape = RoundedCornerShape(8.dp)
                    ) {
                        Text("Login in Terminal", fontSize = 12.sp)
                    }
                }
            }
        }

        OutlinedTextField(
            value = settings.model,
            onValueChange = { v -> onUpdate { it.copy(model = v) } },
            label = { Text("Model") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        OutlinedTextField(
            value = settings.apiKey,
            onValueChange = { v -> onUpdate { it.copy(apiKey = v) } },
            label = { Text("API Key / Token (optional for local Ollama / CLI login)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            visualTransformation = PasswordVisualTransformation()
        )
    }

    SettingsCard(title = "SECURITY & ZERO TRUST POLICY (CON-252)") {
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
    }

    SettingsCard(title = "TOOLS · EMBEDDED LINUX CAPABILITIES") {
        LinuxToolExecutor.defaultToolSpecs().forEach { tool ->
            val enabled = tool.name in settings.enabledTools
            ToggleRow(
                title = tool.name,
                subtitle = tool.description.take(68),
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

    SettingsCard(title = "CONNECTED DAEMONS") {
        val remotes = daemons.filter { !it.isLocal }
        if (remotes.isEmpty()) {
            Text(
                "No remote PCs configured yet. Add any LAN or HTTPS multitool-daemon.",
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
            Text("+ Add / Manage Remote Daemons")
        }
    }

    SettingsCard(title = "MEMORY & ROUTER") {
        ToggleRow(
            title = "Auto-sync /workspace",
            subtitle = "Persist embedded Linux /workspace to Android storage after every turn",
            checked = settings.autoSyncWorkspace,
            onCheckedChange = { v -> onUpdate { it.copy(autoSyncWorkspace = v) } }
        )
        OutlinedTextField(
            value = settings.routerRuleSummary,
            onValueChange = { v -> onUpdate { it.copy(routerRuleSummary = v) } },
            label = { Text("Model Router Rule") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
    }
}

@Composable
private fun InterfaceSettingsFloor(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "FRONTEND & APPEARANCE") {
        ToggleRow(
            title = "Obsidian Dark Theme",
            subtitle = "Switch between Obsidian Dark and Daylight Alabaster Light",
            checked = settings.darkTheme,
            onCheckedChange = { v -> onUpdate { it.copy(darkTheme = v) } }
        )
        ToggleRow(
            title = "Engineering Dot Grid",
            subtitle = "Signature Ultimatool v2 blueprint canvas grid",
            checked = settings.showDotGrid,
            onCheckedChange = { v -> onUpdate { it.copy(showDotGrid = v) } }
        )
    }

    SettingsCard(title = "VOICE · NATIVE ANDROID SPEECH-TO-TEXT") {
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

    SettingsCard(title = "CALLBACKS & TELEGRAM BRIDGE") {
        OutlinedTextField(
            value = settings.callbackUrl,
            onValueChange = { v -> onUpdate { it.copy(callbackUrl = v) } },
            label = { Text("Session Callback URL (optional)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        ToggleRow(
            title = "Telegram Bridge Sync",
            subtitle = "Mirror notifications with connected remote master daemon",
            checked = settings.telegramBridgeEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(telegramBridgeEnabled = v) } }
        )
    }
}

@Composable
private fun WorkspaceSettingsFloor(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    SettingsCard(title = "PROFILES & PIPELINES") {
        OutlinedTextField(
            value = settings.profileName,
            onValueChange = { v -> onUpdate { it.copy(profileName = v) } },
            label = { Text("Active Profile") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
        Text("Default Harness Pipeline Mode", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            HarnessPipelineMode.entries.forEach { mode ->
                FilterChip(
                    selected = settings.pipelineMode == mode,
                    onClick = { onUpdate { it.copy(pipelineMode = mode) } },
                    label = { Text(mode.label, fontSize = 11.5.sp) }
                )
            }
        }
        ToggleRow(
            title = "Verifier-Subagent Gate (CON-244)",
            subtitle = "Require verification proof before closing pipeline todos",
            checked = settings.verifierGateEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(verifierGateEnabled = v) } }
        )
    }

    SettingsCard(title = "BEHAVIOUR · HOOKS & PROTOCOLS") {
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
        HorizontalDivider(color = MaterialTheme.colorScheme.outline)
        Text("Active Behavioral Protocol", fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            listOf("none", "plan-pipeline", "reverse-engineering", "strict-tdd").forEach { proto ->
                FilterChip(
                    selected = settings.activeProtocol == proto,
                    onClick = { onUpdate { it.copy(activeProtocol = proto) } },
                    label = { Text(proto, fontSize = 11.5.sp) }
                )
            }
        }
    }

    SettingsCard(title = "JOURNAL, CHATS & GAMES") {
        ToggleRow(
            title = "Enable Harness Games",
            subtitle = "Allow agent table games on connected remote daemons",
            checked = settings.gamesEnabled,
            onCheckedChange = { v -> onUpdate { it.copy(gamesEnabled = v) } }
        )
    }
}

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
