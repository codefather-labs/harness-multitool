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
    // CORE: Policy (Zero Trust CON-252)
    val approvalPolicy: ToolApprovalPolicy = ToolApprovalPolicy.ASK_EVERY_CALL,
    val zeroTrustMode: ZeroTrustMode = ZeroTrustMode.HUMAN,
    val zeroTrustOnDanger: ZeroTrustOnDanger = ZeroTrustOnDanger.ESCALATE,
    val reviewerModel: String = "",
    // CORE: Memory & Router
    val autoCompactTokenLimit: Int = 32_000,
    val autoSyncWorkspace: Boolean = true,
    val routerRuleSummary: String = "default -> active provider",
    // INTERFACE: Frontend, Callbacks, Telegram, Voice
    val darkTheme: Boolean = true,
    val showDotGrid: Boolean = true,
    val callbackUrl: String = "",
    val telegramBridgeEnabled: Boolean = false,
    val sttLanguage: String = "auto",
    val voiceAutoSendOnRelease: Boolean = false,
    // WORKSPACE: Profiles, Behaviour (Hooks & Protocols), Journal, Chats, Games, Pipelines
    val profileName: String = "default",
    val distroId: String = "alpine",
    val pipelineMode: HarnessPipelineMode = HarnessPipelineMode.NORMAL,
    val activeProtocol: String = "none",
    val disabledHooks: Set<String> = emptySet(),
    val verifierGateEnabled: Boolean = true,
    val gamesEnabled: Boolean = true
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
                approvalPolicy = if (obj.optString("approvalPolicy") == "ALLOW_ALL") {
                    ToolApprovalPolicy.ALLOW_ALL
                } else {
                    ToolApprovalPolicy.ASK_EVERY_CALL
                },
                zeroTrustMode = ZeroTrustMode.fromId(obj.optString("zeroTrustMode", "human")),
                zeroTrustOnDanger = ZeroTrustOnDanger.fromId(obj.optString("zeroTrustOnDanger", "escalate")),
                reviewerModel = obj.optString("reviewerModel", ""),
                autoCompactTokenLimit = obj.optInt("autoCompactTokenLimit", 32_000),
                autoSyncWorkspace = obj.optBoolean("autoSyncWorkspace", true),
                routerRuleSummary = obj.optString("routerRuleSummary", defaults.routerRuleSummary),
                darkTheme = obj.optBoolean("darkTheme", true),
                showDotGrid = obj.optBoolean("showDotGrid", true),
                callbackUrl = obj.optString("callbackUrl", ""),
                telegramBridgeEnabled = obj.optBoolean("telegramBridgeEnabled", false),
                sttLanguage = obj.optString("sttLanguage", "auto"),
                voiceAutoSendOnRelease = obj.optBoolean("voiceAutoSendOnRelease", false),
                profileName = obj.optString("profileName", "default"),
                distroId = obj.optString("distroId", "alpine"),
                pipelineMode = HarnessPipelineMode.fromId(obj.optString("pipelineMode", "normal")),
                activeProtocol = obj.optString("activeProtocol", "none"),
                disabledHooks = jsonToSet(obj.optJSONArray("disabledHooks")) ?: emptySet(),
                verifierGateEnabled = obj.optBoolean("verifierGateEnabled", true),
                gamesEnabled = obj.optBoolean("gamesEnabled", true)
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
                .put("approvalPolicy", s.approvalPolicy.name)
                .put("zeroTrustMode", s.zeroTrustMode.id)
                .put("zeroTrustOnDanger", s.zeroTrustOnDanger.id)
                .put("reviewerModel", s.reviewerModel)
                .put("autoCompactTokenLimit", s.autoCompactTokenLimit)
                .put("autoSyncWorkspace", s.autoSyncWorkspace)
                .put("routerRuleSummary", s.routerRuleSummary)
                .put("darkTheme", s.darkTheme)
                .put("showDotGrid", s.showDotGrid)
                .put("callbackUrl", s.callbackUrl)
                .put("telegramBridgeEnabled", s.telegramBridgeEnabled)
                .put("sttLanguage", s.sttLanguage)
                .put("voiceAutoSendOnRelease", s.voiceAutoSendOnRelease)
                .put("profileName", s.profileName)
                .put("distroId", s.distroId)
                .put("pipelineMode", s.pipelineMode.id)
                .put("activeProtocol", s.activeProtocol)
                .put("disabledHooks", JSONArray(s.disabledHooks.toList()))
                .put("verifierGateEnabled", s.verifierGateEnabled)
                .put("gamesEnabled", s.gamesEnabled)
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
