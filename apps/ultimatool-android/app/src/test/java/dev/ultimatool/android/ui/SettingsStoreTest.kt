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
    fun persistsAndReloadsProviderPolicySttAndTheme() {
        val dir = Files.createTempDirectory("ultimatool-settings").toFile()
        val file = File(dir, "settings.json")

        val store = SettingsStore(file)
        store.update {
            it.copy(
                providerKind = ProviderKind.AGY,
                baseUrl = ProviderKind.AGY.defaultBaseUrl,
                model = "gemini-4-neon-medium",
                apiKey = "sk-test",
                approvalPolicy = ToolApprovalPolicy.ALLOW_ALL,
                zeroTrustMode = ZeroTrustMode.REVIEWER,
                zeroTrustOnDanger = ZeroTrustOnDanger.DENY,
                pipelineMode = HarnessPipelineMode.PLAN,
                disabledHooks = setOf("docs-mirror"),
                sttLanguage = "ru-RU",
                voiceAutoSendOnRelease = true,
                darkTheme = false
            )
        }

        val reloaded = SettingsStore(file).settings.value
        assertEquals(ProviderKind.AGY, reloaded.providerKind)
        assertTrue(reloaded.providerKind.isLinuxDelegate)
        assertEquals("gemini-4-neon-medium", reloaded.model)
        assertEquals(ZeroTrustMode.REVIEWER, reloaded.zeroTrustMode)
        assertEquals(ZeroTrustOnDanger.DENY, reloaded.zeroTrustOnDanger)
        assertEquals(ToolApprovalPolicy.ASK_EVERY_CALL, reloaded.effectiveApprovalPolicy())
        assertEquals(HarnessPipelineMode.PLAN, reloaded.pipelineMode)
        assertFalse(reloaded.isHookEnabled("docs-mirror"))
        assertTrue(reloaded.isHookEnabled("workspace-sync"))
        assertEquals("ru-RU", reloaded.sttLanguage)
        assertTrue(reloaded.voiceAutoSendOnRelease)
        assertFalse(reloaded.darkTheme)
    }
}
