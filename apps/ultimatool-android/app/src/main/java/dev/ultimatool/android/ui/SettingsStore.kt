package dev.ultimatool.android.ui

import dev.ultimatool.android.agent.ProviderConfig
import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject
import java.io.File

data class AppSettings(
    val providerKind: ProviderKind = ProviderKind.OLLAMA,
    val baseUrl: String = ProviderKind.OLLAMA.defaultBaseUrl,
    val apiKey: String = "",
    val model: String = ProviderKind.OLLAMA.defaultModel,
    val approvalPolicy: ToolApprovalPolicy = ToolApprovalPolicy.ASK_EVERY_CALL,
    val distroId: String = "alpine",
    val sttLanguage: String = "auto",
    val darkTheme: Boolean = true
) {
    fun toProviderConfig(): ProviderConfig = ProviderConfig(
        kind = providerKind,
        baseUrl = baseUrl,
        apiKey = apiKey,
        model = model
    )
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
            AppSettings(
                providerKind = kind,
                baseUrl = obj.optString("baseUrl", kind.defaultBaseUrl),
                apiKey = obj.optString("apiKey", ""),
                model = obj.optString("model", kind.defaultModel),
                approvalPolicy = if (obj.optString("approvalPolicy") == "ALLOW_ALL") {
                    ToolApprovalPolicy.ALLOW_ALL
                } else {
                    ToolApprovalPolicy.ASK_EVERY_CALL
                },
                distroId = obj.optString("distroId", "alpine"),
                sttLanguage = obj.optString("sttLanguage", "auto"),
                darkTheme = obj.optBoolean("darkTheme", true)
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
                .put("approvalPolicy", s.approvalPolicy.name)
                .put("distroId", s.distroId)
                .put("sttLanguage", s.sttLanguage)
                .put("darkTheme", s.darkTheme)
            f.writeText(obj.toString(), Charsets.UTF_8)
        }
    }
}
