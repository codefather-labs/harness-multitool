package dev.ultimatool.android.harness

enum class HarnessPipelineMode(val id: String, val label: String, val readOnlyToolsOnly: Boolean = false) {
    NORMAL("normal", "Normal"),
    PLAN("plan", "Plan Mode", readOnlyToolsOnly = true),
    DEBUG("debug", "Debug Pipeline"),
    ORCHESTRATE("orchestrate", "Orchestrate"),
    RAW_AUDIT("raw", "RAW Audit");

    companion object {
        fun fromId(id: String): HarnessPipelineMode =
            entries.firstOrNull { it.id.equals(id, ignoreCase = true) } ?: NORMAL
    }
}

enum class ZeroTrustMode(val id: String, val label: String) {
    OFF("off", "Off"),
    HUMAN("human", "Human Approval"),
    REVIEWER("reviewer", "Security Subagent");

    companion object {
        fun fromId(id: String): ZeroTrustMode =
            entries.firstOrNull { it.id.equals(id, ignoreCase = true) } ?: HUMAN
    }
}

enum class ZeroTrustOnDanger(val id: String, val label: String) {
    ESCALATE("escalate", "Escalate to Human"),
    DENY("deny", "Hard Deny");

    companion object {
        fun fromId(id: String): ZeroTrustOnDanger =
            entries.firstOrNull { it.id.equals(id, ignoreCase = true) } ?: ESCALATE
    }
}

data class HookToggle(
    val id: String,
    val label: String,
    val description: String,
    val enabled: Boolean = true
)

object DefaultHarnessHooks {
    fun all(): List<HookToggle> = listOf(
        HookToggle("docs-mirror", "Docs Mirror", "Verify docs & journal stay in sync on Stop", true),
        HookToggle("workspace-sync", "Workspace Sync", "Auto-persist /workspace to Android storage after turns", true),
        HookToggle("plan-gate", "Plan Mode Read-Only Guard", "Block write_file / edit_file while Plan Mode is active", true),
        HookToggle("zero-trust-audit", "Zero Trust Audit Trail", "Log every tool approval decision to the local journal", true)
    )
}
