package dev.ultimatool.android.ui

import dev.ultimatool.android.agent.ProviderKind
import dev.ultimatool.android.agent.ToolApprovalPolicy
import dev.ultimatool.android.harness.HarnessPipelineMode
import dev.ultimatool.android.harness.ZeroTrustMode
import dev.ultimatool.android.harness.ZeroTrustOnDanger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class SettingsStoreTest {
    @Test
    fun persistsAndReloadsAll19TabSettings() {
        val dir = Files.createTempDirectory("ultimatool-settings").toFile()
        val file = File(dir, "settings.json")

        val store = SettingsStore(file)
        store.update {
            it.copy(
                providerKind = ProviderKind.AGY,
                baseUrl = ProviderKind.AGY.defaultBaseUrl,
                model = "gemini-4-neon-medium",
                apiKey = "sk-test",
                mcpServersSummary = "http://127.0.0.1:9001/mcp",
                approvalPolicy = ToolApprovalPolicy.ALLOW_ALL,
                zeroTrustMode = ZeroTrustMode.REVIEWER,
                zeroTrustOnDanger = ZeroTrustOnDanger.DENY,
                autoCompactTokenLimit = 64_000,
                compactChatDensity = true,
                pipelineNotificationsEnabled = false,
                sttLanguage = "ru-RU",
                voiceAutoSendOnRelease = true,
                profileName = "work",
                distroId = "debian",
                promptLoad = "high",
                pipelineMode = HarnessPipelineMode.PLAN,
                disabledHooks = setOf("docs-mirror"),
                journalAutoMirror = false,
                remoteSyncIntervalSec = 10,
                autoOpenClosedRemoteChats = false,
                planPipelineEnabled = false,
                debugPipelineStepApproval = true,
                orchestrationMaxAgents = 8,
                verifierGateEnabled = false,
                darkTheme = false
            )
        }

        val reloaded = SettingsStore(file).settings.value
        assertEquals(ProviderKind.AGY, reloaded.providerKind)
        assertTrue(reloaded.providerKind.isLinuxDelegate)
        assertEquals("gemini-4-neon-medium", reloaded.model)
        assertEquals("http://127.0.0.1:9001/mcp", reloaded.mcpServersSummary)
        assertEquals(ZeroTrustMode.REVIEWER, reloaded.zeroTrustMode)
        assertEquals(ZeroTrustOnDanger.DENY, reloaded.zeroTrustOnDanger)
        assertEquals(ToolApprovalPolicy.ASK_EVERY_CALL, reloaded.effectiveApprovalPolicy())
        assertEquals(64_000, reloaded.autoCompactTokenLimit)
        assertTrue(reloaded.compactChatDensity)
        assertFalse(reloaded.pipelineNotificationsEnabled)
        assertEquals("ru-RU", reloaded.sttLanguage)
        assertTrue(reloaded.voiceAutoSendOnRelease)
        assertEquals("work", reloaded.profileName)
        assertEquals("debian", reloaded.distroId)
        assertEquals("high", reloaded.promptLoad)
        assertEquals(HarnessPipelineMode.NORMAL, reloaded.pipelineMode)
        assertFalse(reloaded.isHookEnabled("docs-mirror"))
        assertTrue(reloaded.isHookEnabled("workspace-sync"))
        assertFalse(reloaded.journalAutoMirror)
        assertEquals(10, reloaded.remoteSyncIntervalSec)
        assertFalse(reloaded.autoOpenClosedRemoteChats)
        assertFalse(reloaded.planPipelineEnabled)
        assertTrue(reloaded.debugPipelineStepApproval)
        assertEquals(8, reloaded.orchestrationMaxAgents)
        assertFalse(reloaded.verifierGateEnabled)
        assertFalse(reloaded.darkTheme)
    }

    @Test
    fun loadsLegacySettingsWithSafeDefaults() {
        val dir = Files.createTempDirectory("ultimatool-settings-legacy").toFile()
        val file = File(dir, "settings.json")
        file.writeText("""{"providerKind":"ollama","distroId":"alpine","darkTheme":true}""", Charsets.UTF_8)

        val loaded = SettingsStore(file).settings.value
        assertEquals(ProviderKind.OLLAMA, loaded.providerKind)
        assertEquals("debian", loaded.distroId)
        assertEquals("medium", loaded.promptLoad)
        assertEquals(4, loaded.remoteSyncIntervalSec)
        assertTrue(loaded.autoOpenClosedRemoteChats)
        assertTrue(loaded.pipelineNotificationsEnabled)
        assertTrue(loaded.planPipelineEnabled)
        assertFalse(loaded.debugPipelineStepApproval)
        assertEquals(4, loaded.orchestrationMaxAgents)
    }
}
