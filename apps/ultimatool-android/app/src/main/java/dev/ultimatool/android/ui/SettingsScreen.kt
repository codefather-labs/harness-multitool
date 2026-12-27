package dev.ultimatool.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy

@Composable
fun SettingsScreen(
    settings: AppSettings,
    onUpdate: ((AppSettings) -> AppSettings) -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Text("Ultimatool Settings", fontSize = 18.sp, fontWeight = FontWeight.SemiBold)

        Text("Local Agent Provider", fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            ProviderKind.entries.forEach { kind ->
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
                    label = { Text(kind.id, fontSize = 12.sp) }
                )
            }
        }

        OutlinedTextField(
            value = settings.baseUrl,
            onValueChange = { v -> onUpdate { it.copy(baseUrl = v) } },
            label = { Text("Provider Base URL") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true
        )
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
            label = { Text("API Key / Bearer Token (optional for local Ollama)") },
            modifier = Modifier.fillMaxWidth(),
            singleLine = true,
            visualTransformation = PasswordVisualTransformation()
        )

        HorizontalDivider()

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text("Zero Trust Tool Approval", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                Text(
                    "Ask before running every Linux tool call",
                    fontSize = 11.5.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            Switch(
                checked = settings.approvalPolicy == ToolApprovalPolicy.ASK_EVERY_CALL,
                onCheckedChange = { ask ->
                    onUpdate {
                        it.copy(
                            approvalPolicy = if (ask) ToolApprovalPolicy.ASK_EVERY_CALL else ToolApprovalPolicy.ALLOW_ALL
                        )
                    }
                }
            )
        }

        HorizontalDivider()

        Text("Voice Speech-to-Text Language", fontSize = 13.sp, fontWeight = FontWeight.Medium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("auto" to "Auto", "ru-RU" to "Русский", "en-US" to "English").forEach { (tag, label) ->
                FilterChip(
                    selected = settings.sttLanguage == tag,
                    onClick = { onUpdate { it.copy(sttLanguage = tag) } },
                    label = { Text(label) }
                )
            }
        }

        HorizontalDivider()

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text("Dark Theme (Obsidian)", fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Switch(
                checked = settings.darkTheme,
                onCheckedChange = { dark -> onUpdate { it.copy(darkTheme = dark) } }
            )
        }

        Spacer(Modifier.height(24.dp))
    }
}
