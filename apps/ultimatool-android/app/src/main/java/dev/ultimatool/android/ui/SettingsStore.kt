package dev.ultimatool.android.ui

import dev.ultimatool.android.agent.ProviderConfig
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy
import dev.ultimatool.android.harness.DefaultHarnessHooks
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.harness.ZeroTrustMode
import dev.ultimatool.android.harness.ZeroTrustOnDanger
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class AppSettings(
    // CORE: Provider
    val providerKind: ProviderKind = ProviderKind.OLLAMA,
    val baseUrl: String = ProviderKind.OLLAMA.defaultBaseUrl,
    val apiKey: String = "",
    val model: String = ProviderKind.OLLAMA.defaultModel,
    // CORE: Tools
    val enabledTools: Set<String> = setOf("shell", "read_file", "write_file", "edit_file", "list_dir", "search_files"),
    val mcpServersSummary: String = "",
    // CORE: Policy (Zero Trust CON-252)
    val approvalPolicy: ToolApprovalPolicy = ToolApprovalPolicy.ASK_EVERY_CALL,
    val zeroTrustMode: ZeroTrustMode = ZeroTrustMode.HUMAN,
    val zeroTrustOnDanger: ZeroTrustOnDanger = ZeroTrustOnDanger.ESCALATE,
    val reviewerModel: String = "",
    // CORE: Memory & Router
    val autoCompactTokenLimit: Int = 0, // 0 = Auto (model's native context window)
    val autoSyncWorkspace: Boolean = true,
    val routerRuleSummary: String = "default -> active provider",
    // INTERFACE: Frontend, Callbacks, Telegram, Voice, Mobile QR
    val darkTheme: Boolean = true,
    val showDotGrid: Boolean = true,
    val compactChatDensity: Boolean = false,
    val callbackUrl: String = "",
    val pipelineNotificationsEnabled: Boolean = true,
    val telegramBridgeEnabled: Boolean = false,
    val sttLanguage: String = "auto",
    val voiceAutoSendOnRelease: Boolean = false,
    // WORKSPACE: Profiles, Theme, Behaviour, Protocols, Journal, Chats, Games, Pipelines, Team
    val profileName: String = "default",
    val distroId: String = "debian",
    val promptLoad: String = "medium",
    val pipelineMode: HarnessPipelineMode = HarnessPipelineMode.NORMAL,
    val activeProtocol: String = "none",
    val disabledHooks: Set<String> = emptySet(),
    val journalAutoMirror: Boolean = true,
    val remoteSyncIntervalSec: Int = 4,
    val autoOpenClosedRemoteChats: Boolean = true,
    val gamesEnabled: Boolean = true,
    val planPipelineEnabled: Boolean = true,
    val debugPipelineStepApproval: Boolean = false,
    val orchestrationMaxAgents: Int = 4,
    val verifierGateEnabled: Boolean = true
) {
    fun toProviderConfig(): ProviderConfig = ProviderConfig(
        kind = providerKind,
        baseUrl = baseUrl,
        apiKey = apiKey,
        model = model
    )

    fun effectiveApprovalPolicy(): ToolApprovalPolicy =
        if (zeroTrustMode != ZeroTrustMode.OFF) ToolApprovalPolicy.ASK_EVERY_CALL else approvalPolicy

    fun isHookEnabled(hookId: String): Boolean = hookId !in disabledHooks
}

class SettingsStore(
    private val file: File? = null
) {
    private val _settings = MutableStateFlow(load())
    val settings: StateFlow<AppSettings> = _settings.asStateFlow()

    fun update(transform: (AppSettings) -> AppSettings) {
        val next = transform(_settings.value)
        _settings.value = next
        save(next)
    }

    private fun load(): AppSettings {
        val f = file ?: return AppSettings()
        if (!f.isFile) return AppSettings()
        return runCatching {
            val obj = JSONObject(f.readText(Charsets.UTF_8))
            val kind = ProviderKind.fromId(obj.optString("providerKind", "ollama"))
            val defaults = AppSettings()
            AppSettings(
                providerKind = kind,
                baseUrl = obj.optString("baseUrl", kind.defaultBaseUrl),
                apiKey = obj.optString("apiKey", ""),
                model = obj.optString("model", kind.defaultModel),
                enabledTools = jsonToSet(obj.optJSONArray("enabledTools")) ?: defaults.enabledTools,
                mcpServersSummary = obj.optString("mcpServersSummary", ""),
                approvalPolicy = if (obj.optString("approvalPolicy") == "ALLOW_ALL") {
                    ToolApprovalPolicy.ALLOW_ALL
                } else {
                    ToolApprovalPolicy.ASK_EVERY_CALL
                },
                zeroTrustMode = ZeroTrustMode.fromId(obj.optString("zeroTrustMode", "human")),
                zeroTrustOnDanger = ZeroTrustOnDanger.fromId(obj.optString("zeroTrustOnDanger", "escalate")),
                reviewerModel = obj.optString("reviewerModel", ""),
                autoCompactTokenLimit = obj.optInt("autoCompactTokenLimit", 0),
                autoSyncWorkspace = obj.optBoolean("autoSyncWorkspace", true),
                routerRuleSummary = obj.optString("routerRuleSummary", defaults.routerRuleSummary),
                darkTheme = obj.optBoolean("darkTheme", true),
                showDotGrid = obj.optBoolean("showDotGrid", true),
                compactChatDensity = obj.optBoolean("compactChatDensity", false),
                callbackUrl = obj.optString("callbackUrl", ""),
                pipelineNotificationsEnabled = obj.optBoolean("pipelineNotificationsEnabled", true),
                telegramBridgeEnabled = obj.optBoolean("telegramBridgeEnabled", false),
                sttLanguage = obj.optString("sttLanguage", "auto"),
                voiceAutoSendOnRelease = obj.optBoolean("voiceAutoSendOnRelease", false),
                profileName = obj.optString("profileName", "default"),
                // CON-255 requires Debian 13 (glibc) for Rust backend (multitool bridge) & all provider CLIs;
                // migrate any legacy "alpine" persisted in settings.json from earlier builds.
                distroId = "debian",
                promptLoad = obj.optString("promptLoad", "medium").ifBlank { "medium" },
                // Pipelines are per-task, never a stale global persisted default mode
                pipelineMode = HarnessPipelineMode.NORMAL,
                activeProtocol = obj.optString("activeProtocol", "none"),
                disabledHooks = jsonToSet(obj.optJSONArray("disabledHooks")) ?: emptySet(),
                journalAutoMirror = obj.optBoolean("journalAutoMirror", true),
                remoteSyncIntervalSec = obj.optInt("remoteSyncIntervalSec", 4).coerceIn(2, 60),
                autoOpenClosedRemoteChats = obj.optBoolean("autoOpenClosedRemoteChats", true),
                gamesEnabled = obj.optBoolean("gamesEnabled", true),
                planPipelineEnabled = obj.optBoolean("planPipelineEnabled", true),
                debugPipelineStepApproval = obj.optBoolean("debugPipelineStepApproval", false),
                orchestrationMaxAgents = obj.optInt("orchestrationMaxAgents", 4).coerceIn(1, 8),
                verifierGateEnabled = obj.optBoolean("verifierGateEnabled", true)
            )
        }.getOrDefault(AppSettings())
    }

    private fun save(s: AppSettings) {
        val f = file ?: return
        runCatching {
            f.parentFile?.mkdirs()
            val obj = JSONObject()
                .put("providerKind", s.providerKind.id)
                .put("baseUrl", s.baseUrl)
                .put("apiKey", s.apiKey)
                .put("model", s.model)
                .put("enabledTools", JSONArray(s.enabledTools.toList()))
                .put("mcpServersSummary", s.mcpServersSummary)
                .put("approvalPolicy", s.approvalPolicy.name)
                .put("zeroTrustMode", s.zeroTrustMode.id)
                .put("zeroTrustOnDanger", s.zeroTrustOnDanger.id)
                .put("reviewerModel", s.reviewerModel)
                .put("autoCompactTokenLimit", s.autoCompactTokenLimit)
                .put("autoSyncWorkspace", s.autoSyncWorkspace)
                .put("routerRuleSummary", s.routerRuleSummary)
                .put("darkTheme", s.darkTheme)
                .put("showDotGrid", s.showDotGrid)
                .put("compactChatDensity", s.compactChatDensity)
                .put("callbackUrl", s.callbackUrl)
                .put("pipelineNotificationsEnabled", s.pipelineNotificationsEnabled)
                .put("telegramBridgeEnabled", s.telegramBridgeEnabled)
                .put("sttLanguage", s.sttLanguage)
                .put("voiceAutoSendOnRelease", s.voiceAutoSendOnRelease)
                .put("profileName", s.profileName)
                .put("distroId", s.distroId)
                .put("promptLoad", s.promptLoad)
                .put("pipelineMode", s.pipelineMode.id)
                .put("activeProtocol", s.activeProtocol)
                .put("disabledHooks", JSONArray(s.disabledHooks.toList()))
                .put("journalAutoMirror", s.journalAutoMirror)
                .put("remoteSyncIntervalSec", s.remoteSyncIntervalSec)
                .put("autoOpenClosedRemoteChats", s.autoOpenClosedRemoteChats)
                .put("gamesEnabled", s.gamesEnabled)
                .put("planPipelineEnabled", s.planPipelineEnabled)
                .put("debugPipelineStepApproval", s.debugPipelineStepApproval)
                .put("orchestrationMaxAgents", s.orchestrationMaxAgents)
                .put("verifierGateEnabled", s.verifierGateEnabled)
            f.writeText(obj.toString(), Charsets.UTF_8)
        }
    }

    private fun jsonToSet(arr: JSONArray?): Set<String>? {
        if (arr == null) return null
        return buildSet {
            for (i in 0 until arr.length()) {
                val v = arr.optString(i, "")
                if (v.isNotBlank()) add(v)
            }
        }
    }

    companion object {
        val ALL_HOOKS = DefaultHarnessHooks.all()
    }
}
